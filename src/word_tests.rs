//! Word files made into tagged PDFs. The Word files are written here, part by part, so the
//! tests need no files of their own: a form holding every kind of field, and a document with a
//! footnote, lists, a table, a link and text in another language.

use super::*;
use crate::forms::FieldKind;
use crate::model::Kid;
use crate::util::*;

// ----- a Word file -----

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// A ZIP file with its parts stored as they are.
fn zip(parts: &[(&str, String)]) -> Vec<u8> {
    let (mut out, mut central) = (vec![], vec![]);
    for (name, body) in parts {
        let (crc, len, at) = (crc32(body.as_bytes()), body.len() as u32, out.len() as u32);
        let common = |v: &mut Vec<u8>| {
            v.extend(20u16.to_le_bytes());
            v.extend([0u8; 4]); // flags, method: stored
            v.extend(0u16.to_le_bytes());
            v.extend(0x21u16.to_le_bytes()); // 1 January 1980
            v.extend(crc.to_le_bytes());
            v.extend(len.to_le_bytes());
            v.extend(len.to_le_bytes());
            v.extend((name.len() as u16).to_le_bytes());
            v.extend(0u16.to_le_bytes());
        };
        out.extend(0x0403_4b50u32.to_le_bytes());
        common(&mut out);
        out.extend(name.as_bytes());
        out.extend(body.as_bytes());
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        common(&mut central);
        central.extend([0u8; 10]); // comment length, disk, attributes
        central.extend(at.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let (at, size, n) = (out.len() as u32, central.len() as u32, parts.len() as u16);
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;

fn run_with(text: &str, rpr: &str) -> String {
    let rpr = if rpr.is_empty() { String::new() } else { format!("<w:rPr>{rpr}</w:rPr>") };
    format!(r#"<w:r>{rpr}<w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn run(text: &str) -> String {
    run_with(text, "")
}

fn para_with(inner: &str, ppr: &str) -> String {
    let ppr = if ppr.is_empty() { String::new() } else { format!("<w:pPr>{ppr}</w:pPr>") };
    format!("<w:p>{ppr}{inner}</w:p>")
}

fn para(inner: &str) -> String {
    para_with(inner, "")
}

fn styled(style: &str, text: &str) -> String {
    para_with(&run(text), &format!(r#"<w:pStyle w:val="{style}"/>"#))
}

fn item(list: u32, level: u32, text: &str) -> String {
    para_with(&run(text), &format!(r#"<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{list}"/></w:numPr>"#))
}

/// A legacy form field: its `w:ffData`, its field code and, for a text field, its result.
fn legacy(code: &str, ff: &str, result: Option<&str>) -> String {
    let result = result.map(|r| format!(r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>{}"#, run(r))).unwrap_or_default();
    format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData>{ff}</w:ffData></w:fldChar></w:r><w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r>{result}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

fn legacy_text(name: &str, value: &str, status: &str, max_len: &str) -> String {
    let status = if status.is_empty() { String::new() } else { format!(r#"<w:statusText w:type="text" w:val="{status}"/>"#) };
    let default = if value.is_empty() { String::new() } else { format!(r#"<w:default w:val="{value}"/>"#) };
    let ff = format!(r#"<w:name w:val="{name}"/><w:enabled/>{status}<w:textInput>{default}{max_len}</w:textInput>"#);
    // an empty text field holds five en spaces
    legacy("FORMTEXT", &ff, Some(if value.is_empty() { "\u{2002}\u{2002}\u{2002}\u{2002}\u{2002}" } else { value }))
}

fn legacy_check(name: &str, checked: bool, status: &str) -> String {
    let status = if status.is_empty() { String::new() } else { format!(r#"<w:statusText w:type="text" w:val="{status}"/>"#) };
    let ff = format!(r#"<w:name w:val="{name}"/><w:enabled/>{status}<w:checkBox><w:sizeAuto/><w:default w:val="{}"/></w:checkBox>"#, checked as u8);
    legacy("FORMCHECKBOX", &ff, None)
}

fn legacy_list(name: &str, entries: &[&str], chosen: usize) -> String {
    let entries: String = entries.iter().map(|e| format!(r#"<w:listEntry w:val="{e}"/>"#)).collect();
    legacy("FORMDROPDOWN", &format!(r#"<w:name w:val="{name}"/><w:enabled/><w:ddList><w:result w:val="{chosen}"/>{entries}</w:ddList>"#), None)
}

fn control(pr: &str, content: &str) -> String {
    format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>")
}

fn titled(title: &str) -> String {
    if title.is_empty() { String::new() } else { format!(r#"<w:alias w:val="{title}"/>"#) }
}

const HELD: &str = r#"<w:rStyle w:val="PlaceholderText"/>"#;

fn tick(checked: bool, title: &str) -> String {
    let pr = format!(
        r#"{}<w14:checkbox><w14:checked w14:val="{}"/><w14:checkedState w14:val="2612" w14:font="MS Gothic"/><w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/></w14:checkbox>"#,
        titled(title),
        checked as u8
    );
    control(&pr, &run_with(if checked { "\u{2612}" } else { "\u{2610}" }, r#"<w:rFonts w:ascii="MS Gothic" w:eastAsia="MS Gothic" w:hAnsi="MS Gothic" w:hint="eastAsia"/>"#))
}

fn choice(kind: &str, items: &[(&str, &str)], value: &str, title: &str) -> String {
    let items: String = items.iter().map(|(shown, stored)| format!(r#"<w:listItem w:displayText="{shown}" w:value="{stored}"/>"#)).collect();
    let empty = if value.is_empty() { "<w:showingPlcHdr/>" } else { "" };
    let pr = format!(r#"{}{empty}<w:{kind}><w:listItem w:value="Choose an item."/>{items}</w:{kind}>"#, titled(title));
    control(&pr, &if value.is_empty() { run_with("Choose an item.", HELD) } else { run(value) })
}

/// A plain text control: holding `value`, or empty and showing `shown`.
fn text_control(value: &str, shown: &str, more: &str) -> String {
    let empty = if value.is_empty() { "<w:showingPlcHdr/>" } else { "" };
    control(&format!("{empty}{more}<w:text/>"), &if value.is_empty() { run_with(shown, HELD) } else { run(value) })
}

fn date_control() -> String {
    control(r#"<w:showingPlcHdr/><w:date><w:dateFormat w:val="M/d/yyyy"/><w:lid w:val="en-US"/><w:storeMappedDataAs w:val="dateTime"/><w:calendar w:val="gregorian"/></w:date>"#, &run_with("Click or tap to enter a date.", HELD))
}

fn table(rows: &[[&str; 2]]) -> String {
    let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"].iter().map(|s| format!(r#"<w:{s} w:val="single" w:sz="4" w:space="0" w:color="000000"/>"#)).collect();
    let rows: String = rows
        .iter()
        .enumerate()
        .map(|(i, cells)| {
            let cells: String = cells.iter().map(|c| format!(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{}</w:tc>"#, para(&run(c)))).collect();
            format!("<w:tr>{}{cells}</w:tr>", if i == 0 { "<w:trPr><w:tblHeader/></w:trPr>" } else { "" })
        })
        .collect();
    format!(r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblBorders>{borders}</w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>{rows}</w:tbl>"#)
}

fn styles() -> String {
    styles_in(r#"<w:lang w:val="en-US"/>"#)
}

/// The styles, with `language` as what they say of the document's language.
fn styles_in(language: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles {W}>
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial"/><w:sz w:val="22"/>{language}</w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="56"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="24"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="FootnoteText"><w:name w:val="footnote text"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="20"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="PlaceholderText"><w:name w:val="Placeholder Text"/><w:rPr><w:color w:val="666666"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>
</w:styles>"#
    )
}

fn numbering() -> String {
    let level = |i: u32, format: &str, text: &str| {
        let font = if format == "bullet" { r#"<w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol" w:hint="default"/></w:rPr>"# } else { "" };
        format!(
            r#"<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr>{font}</w:lvl>"#,
            720 * (i + 1)
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering {W}>
<w:numPicBullet w:numPicBulletId="0"><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" style="width:9pt;height:9pt"><v:imagedata r:id="rId1"/></v:shape></w:pict></w:numPicBullet>
<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/>{}{}</w:abstractNum>
<w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="hybridMultilevel"/>{}{}</w:abstractNum>
<w:abstractNum w:abstractNumId="3">{}</w:abstractNum>
<w:abstractNum w:abstractNumId="2">{}</w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
<w:num w:numId="3"><w:abstractNumId w:val="2"/></w:num>
<w:num w:numId="4"><w:abstractNumId w:val="3"/></w:num>
</w:numbering>"#,
        level(0, "bullet", "&#xF0B7;"),
        level(1, "bullet", "o"),
        level(0, "decimal", "%1."),
        level(1, "lowerLetter", "%2."),
        // a picture for a bullet
        level(0, "bullet", "&#xF0B7;").replace("<w:lvlJc", r#"<w:lvlPicBulletId w:val="0"/><w:lvlJc"#),
        // kept from Word 6: room for the number, whatever the tab stops
        level(0, "decimal", "Number %1.").replace("<w:lvlJc", r#"<w:legacy w:legacy="1" w:legacySpace="0" w:legacyIndent="360"/><w:lvlJc"#)
    )
}

fn footnotes() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes {W}>
<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>
<w:footnote w:id="1"><w:p><w:pPr><w:pStyle w:val="FootnoteText"/></w:pPr><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Tea is served at four.</w:t></w:r></w:p></w:footnote>
</w:footnotes>"#
    )
}

/// A Word file with `body` as its text and, when not empty, `title` as its Title property.
fn docx(body: &str, title: &str) -> Vec<u8> {
    docx_styled(body, title, styles())
}

/// [`docx`] with its styles given.
fn docx_styled(body: &str, title: &str, styles: String) -> Vec<u8> {
    docx_set(body, title, styles, "")
}

/// [`docx_styled`] with what its settings hold, if any.
fn docx_set(body: &str, title: &str, styles: String, settings: &str) -> Vec<u8> {
    docx_with(body, title, styles, settings, &[])
}

/// [`docx_set`] with parts of its own, each its name in `word/`, the kind of its relationship (its id is
/// `part` and its place in the list) and its XML; one with the name of a part above takes its place.
fn docx_with(body: &str, title: &str, styles: String, settings: &str, own: &[(&'static str, &str, String)]) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W}><w:body>{body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let part = |name: &str, kind: &str| format!(r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-{kind}+xml"/>"#);
    let mut types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{}{}{}{}"#,
        part("word/document.xml", "officedocument.wordprocessingml.document.main"),
        part("word/styles.xml", "officedocument.wordprocessingml.styles"),
        part("word/numbering.xml", "officedocument.wordprocessingml.numbering"),
        part("word/footnotes.xml", "officedocument.wordprocessingml.footnotes")
    );
    let rel = |id: u32, kind: &str, target: &str| format!(r#"<Relationship Id="rId{id}" Type="http://schemas.openxmlformats.org/{kind}" Target="{target}"/>"#);
    let relationships = |inner: String| format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{inner}</Relationships>"#);
    let mut rels = rel(1, "officeDocument/2006/relationships/officeDocument", "word/document.xml");
    let mut parts: Vec<(&str, String)> = vec![];
    if !title.is_empty() {
        types.push_str(&part("docProps/core.xml", "package.core-properties"));
        rels.push_str(&rel(2, "package/2006/relationships/metadata/core-properties", "docProps/core.xml"));
        parts.push((
            "docProps/core.xml",
            format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title></cp:coreProperties>"#),
        ));
    }
    let mut settings_rel = String::new();
    if !settings.is_empty() {
        types.push_str(&part("word/settings.xml", "officedocument.wordprocessingml.settings"));
        settings_rel = rel(5, "officeDocument/2006/relationships/settings", "settings.xml");
        parts.push(("word/settings.xml", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {W}>{settings}</w:settings>"#)));
    }
    // Two fonts no computer has: one with serifs, one with another name.
    types.push_str(&part("word/fontTable.xml", "officedocument.wordprocessingml.fontTable"));
    parts.push((
        "word/fontTable.xml",
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:fonts {W}><w:font w:name="Old Garden Serif"><w:family w:val="roman"/></w:font><w:font w:name="Old Garden Mono"><w:altName w:val="Courier New"/><w:family w:val="modern"/></w:font></w:fonts>"#),
    ));
    // A picture for those that show one: four dots, each byte of it a plain character.
    types.push_str(r#"<Default Extension="bmp" ContentType="image/bmp"/>"#);
    let mut dots = b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x02\0\0\0\x01\0\x18\0".to_vec();
    dots.resize(0x36, 0);
    dots.resize(0x46, 0x7F);
    parts.push(("word/media/dots.bmp", dots.into_iter().map(char::from).collect()));
    let known = ["word/footnotes.xml"];
    // A part of another kind is told by what is in it.
    for (name, kind, _) in own.iter().filter(|o| !known.contains(&o.0) && o.1 != "aFChunk") {
        let kind = match *kind {
            "diagramData" => "openxmlformats-officedocument.drawingml.diagramData",
            "header" => "openxmlformats-officedocument.wordprocessingml.header",
            "customXml" => "openxmlformats-officedocument.customXmlProperties",
            _ => "ms-office.drawingml.diagramDrawing",
        };
        types.push_str(&format!(r#"<Override PartName="/{name}" ContentType="application/vnd.{kind}+xml"/>"#));
    }
    let more: String = own
        .iter()
        .enumerate()
        .filter(|(_, o)| !known.contains(&o.0))
        .map(|(i, (name, kind, _))| {
            let base = if *kind == "diagramDrawing" { "http://schemas.microsoft.com/office/2007" } else { "http://schemas.openxmlformats.org/officeDocument/2006" };
            format!(r#"<Relationship Id="part{i}" Type="{base}/relationships/{kind}" Target="/{name}"/>"#)
        })
        .collect();
    types.push_str("</Types>");
    let doc_rels = relationships(format!(
        r#"{settings_rel}{more}{}{}{}{}{}<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/" TargetMode="External"/>"#,
        rel(1, "officeDocument/2006/relationships/styles", "styles.xml"),
        rel(2, "officeDocument/2006/relationships/numbering", "numbering.xml"),
        rel(3, "officeDocument/2006/relationships/footnotes", "footnotes.xml"),
        rel(6, "officeDocument/2006/relationships/fontTable", "fontTable.xml"),
        rel(7, "officeDocument/2006/relationships/image", "media/dots.bmp")
    ));
    let mut all = vec![("[Content_Types].xml", types), ("_rels/.rels", relationships(rels)), ("word/document.xml", document), ("word/_rels/document.xml.rels", doc_rels), ("word/styles.xml", styles), ("word/numbering.xml", numbering()), ("word/_rels/numbering.xml.rels", relationships(rel(1, "officeDocument/2006/relationships/image", "media/dots.bmp"))), ("word/footnotes.xml", footnotes())];
    all.extend(parts);
    for (name, _, xml) in own {
        all.retain(|(n, _)| n != name);
        all.push((name, xml.clone()));
    }
    zip(&all)
}

/// A form with every kind of field: legacy text fields (one filled in and named by its status
/// bar text, one empty), legacy check boxes, a legacy drop-down list with text after it, check
/// box controls, lists to choose from, and controls for text and a date, empty and filled in.
pub(crate) fn form() -> Vec<u8> {
    let body = [
        styled("Title", "Sign-up form"),
        styled("Heading1", "Your details"),
        para(&format!("{}{}", run("Name: "), legacy_text("FullName", "Ada Lovelace", "Your full name", ""))),
        para(&format!("{}{}", run("Email: "), legacy_text("Email", "", "", r#"<w:maxLength w:val="40"/>"#))),
        para(&format!("{}{}{}{}", legacy_check("News", true, "Send me the newsletter"), run(" Newsletter   "), legacy_check("Share", false, ""), run(" Share my address"))),
        para(&format!("{}{}{}", run("Colour: "), legacy_list("Colour", &["Red", "Green", "Blue"], 1), run(" is the one I like."))),
        styled("Heading1", "More about you"),
        para(&format!("{}{}{}{}", tick(true, "I agree to the rules"), run(" I agree   "), tick(false, ""), run(" Remember me"))),
        para(&format!("{}{}", run("Country: "), choice("dropDownList", &[("France", "FR"), ("Japan", "JP")], "", ""))),
        para(&format!("{}{}", run("City: "), choice("comboBox", &[("Paris", "Paris"), ("Kyoto", "Kyoto")], "Paris", "City you live in"))),
        para(&format!("{}{}", run("Notes: "), text_control("", "Click or tap here to enter text.", ""))),
        para(&format!("{}{}", run("Nickname: "), text_control("", "What your friends call you", ""))),
        para(&format!("{}{}", run("Author: "), text_control("Grace Hopper", "", ""))),
        para(&format!("{}{}{}", run("Date: "), date_control(), run(" (today)"))),
    ];
    docx(&body.concat(), "")
}

/// A document with a footnote, a sentence in French, a link, a paragraph all in French, a
/// bulleted and a numbered list with a second level each, and a table with a header row.
fn garden() -> Vec<u8> {
    let note = r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="1"/></w:r>"#;
    let french = r#"<w:lang w:val="fr-FR"/>"#;
    let link = format!(r#"<w:hyperlink r:id="rId4">{}</w:hyperlink>"#, run_with("the example site", r#"<w:rStyle w:val="Hyperlink"/>"#));
    let body = [
        styled("Heading1", "Garden notes"),
        para(&format!("{}{note}{}{}{}{link}{}", run("Roses need sun"), run(" and water. "), run_with("Bonjour le jardin.", french), run(" See "), run("."))),
        para(&run_with("Tout ce paragraphe est en fran\u{e7}ais.", french)),
        styled("Heading2", "Tools"),
        item(1, 0, "Spade"),
        item(1, 0, "Fork"),
        item(1, 1, "Hand fork"),
        item(1, 1, "Border fork"),
        item(1, 0, "Rake"),
        styled("Heading2", "Steps"),
        item(2, 0, "Dig"),
        item(2, 0, "Plant"),
        item(2, 1, "Deep"),
        item(2, 0, "Water"),
        styled("Heading2", "Harvest"),
        table(&[["Plant", "Month"], ["Peas", "June"], ["Leeks", "October"]]),
        para(""),
    ];
    docx(&body.concat(), "Garden notes for the year")
}

// ----- reading the PDF made from it -----

fn open(word: &[u8]) -> PdfDoc {
    PdfDoc::load(to_pdf(word, None).expect("the Word file is made into a PDF"), None).expect("the PDF opens")
}

/// The tags, one a line, indented by depth: each tag's type, its language when it has one, and
/// what it holds in the order it holds it (text in quotes, a tag as `<Type>`, an annotation
/// as `@`).
fn outline(d: &PdfDoc) -> String {
    fn walk(d: &PdfDoc, id: lopdf::ObjectId, depth: usize, out: &mut String) {
        let n = &d.tree.nodes[&id];
        let holds: Vec<String> = n
            .kids
            .iter()
            .map(|k| match k {
                Kid::Elem(e) => format!("<{}>", d.tree.nodes[e].role()),
                Kid::Mcr { mcid, pg, stm, .. } => format!("{:?}", d.page_of_mcr(n, *pg).map(|p| d.content[p].text_of((*stm, *mcid))).unwrap_or_default()),
                Kid::Objr { .. } => "@".to_string(),
                Kid::BadMcr => "?".to_string(),
            })
            .collect();
        let lang = n.lang.as_ref().map(|l| format!(" [{l}]")).unwrap_or_default();
        out.push_str(&format!("{}{}{lang}: {}\n", " ".repeat(depth), n.role(), holds.join(" ")));
        for e in n.elem_kids() {
            walk(d, e, depth + 1, out);
        }
    }
    let mut out = String::new();
    for r in &d.tree.roots {
        walk(d, *r, 0, &mut out);
    }
    out
}

fn fails(d: &PdfDoc) -> Vec<String> {
    crate::checks::run(d, crate::checks::Options::default()).issues.into_iter().filter(|i| i.sev == crate::checks::Sev::Fail).map(|i| format!("{} / {}: {}", i.group, i.check, i.msg)).collect()
}

#[test]
fn a_word_forms_fields_become_pdf_form_fields_with_their_names_and_states() {
    let d = open(&form());
    let fields: Vec<crate::forms::Field> = crate::forms::fields(&d).into_iter().flatten().collect();
    let said: Vec<String> = fields
        .iter()
        .map(|f| {
            let state = match (f.checked, &f.value) {
                (Some(on), _) => if on { " [on]" } else { " [off]" }.to_string(),
                (None, Some(v)) => format!(" = {v}"),
                (None, None) => String::new(),
            };
            format!("{}: {}{state}", f.kind.words(), f.tu.clone().unwrap_or_default())
        })
        .collect();
    println!("{}", said.join("\n"));
    assert_eq!(
        said,
        [
            // a legacy field's status bar text is its name; without one, the words of its paragraph
            "Text field: Your full name = Ada Lovelace",
            "Text field: Email",
            "Check box: Send me the newsletter [on]",
            "Check box: Share my address [off]",
            "Drop-down list: Colour = Green",
            // a control's title is its name; without one, the words of its paragraph
            "Check box: I agree to the rules [on]",
            "Check box: Remember me [off]",
            "Drop-down list: Country",
            "Drop-down list: City you live in = Paris",
            "Text field: Notes",
            // the words an empty control shows name it when its author wrote them
            "Text field: What your friends call you",
            "Text field: Date",
        ]
    );
    assert!(fields.iter().all(|f| f.owner.is_some_and(|o| d.tree.nodes[&o].role() == "Form")), "every field is in a Form tag");
    assert!(fields.iter().all(|f| f.kind != FieldKind::Text || f.rect[2] - f.rect[0] > 25.0), "a field to write in has room to write in");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_field_is_read_where_it_stands_in_its_paragraph() {
    let d = open(&form());
    let tags = outline(&d);
    println!("{tags}");
    for line in [
        r#" P: "Name: " <Form>"#,
        // (TagCraft's Insert Spaces ends a paragraph with a space)
        r#" P: <Form> " Newsletter   " <Form> " Share my address ""#,
        r#" P: "Colour: " <Form> " is the one I like. ""#,
        r#" P: <Form> " I agree   " <Form> " Remember me ""#,
        // a control that is filled in is the document's text
        r#" P: "Author: Grace Hopper ""#,
        r#" P: "Date: " <Form> " (today)""#,
        "  Form: @",
    ] {
        assert!(tags.lines().any(|l| l == line), "no line {line:?} in\n{tags}");
    }
}

#[test]
fn what_a_field_shows_is_in_the_field_not_on_the_page() {
    let d = open(&form());
    let page: String = d.content[0].items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join(" ");
    for gone in ["Ada Lovelace", "Green", "Paris", "Choose an item", "Click or tap", "What your friends call you"] {
        assert!(!page.contains(gone), "{gone:?} is still on the page");
    }
    assert!(page.contains("Grace Hopper"));
    // no group drawn for a field is left in the page's content
    let content = lopdf::content::Content::decode(&d.doc.get_page_content(d.pages[0])).unwrap();
    let marked = content.operations.iter().filter(|op| op.operator == "BDC").filter(|op| matches!(op.operands.get(1), Some(lopdf::Object::Dictionary(p)) if p.has(b"BBox"))).count();
    assert_eq!(marked, 0);
    // each field that shows something draws it in its appearance
    for f in crate::forms::fields(&d).into_iter().flatten() {
        // an empty control shows the words Word prints in it, an empty field of an old form nothing
        let shows = f.tu.as_deref() != Some("Email");
        let widget = d.doc.get_dictionary(f.annot).unwrap();
        let normal = get_dict(&d.doc, widget, b"AP").and_then(|ap| ap.get(b"N").ok()).map(|n| deref(&d.doc, n).clone());
        let draws = |o: &lopdf::Object| matches!(o, lopdf::Object::Stream(s) if get_dict(&d.doc, &s.dict, b"Resources").is_some_and(|r| r.has(b"XObject")));
        let drawn = match (&normal, f.kind) {
            (Some(lopdf::Object::Dictionary(states)), FieldKind::Check) => states.get(b"Yes").is_ok_and(|on| draws(deref(&d.doc, on))),
            (Some(n), _) => draws(n),
            (None, _) => false,
        };
        assert_eq!(drawn, shows, "{:?}", f.tu);
    }
}

#[test]
fn notes_lists_tables_links_and_languages_are_tagged() {
    let d = open(&garden());
    let tags = outline(&d);
    println!("{tags}");
    assert_eq!(d.title().as_deref(), Some("Garden notes for the year"));
    assert_eq!(d.pdfua_part(), Some(1));
    assert_eq!(d.viewer_pref(b"DisplayDocTitle"), Some(lopdf::Object::Boolean(true)));
    assert_eq!(fails(&d), Vec::<String>::new());
    let want = r#"Document [en-US]: <H1> <P> <P> <H2> <L> <H2> <L> <H2> <Table> <Note>
 H1: "Garden notes "
 P: "Roses need sun" <Reference> " and water. " <Span> " See " <Link> ". "
  Reference: "1"
  Span [fr-FR]: "Bonjour le jardin."
  Link: @ "the example site"
 P [fr-FR]: "Tout ce paragraphe est en français. "
 H2: "Tools "
 L: <LI> <LI> <LI>
  LI: <Lbl> <LBody>
   Lbl: "• "
   LBody: "Spade "
  LI: <Lbl> <LBody>
   Lbl: "• "
   LBody: "Fork " <L>
    L: <LI> <LI>
     LI: <Lbl> <LBody>
      Lbl: "ο "
      LBody: "Hand fork "
     LI: <Lbl> <LBody>
      Lbl: "ο "
      LBody: "Border fork "
  LI: <Lbl> <LBody>
   Lbl: "• "
   LBody: "Rake "
 H2: "Steps "
 L: <LI> <LI> <LI>
  LI: <Lbl> <LBody>
   Lbl: "1. "
   LBody: "Dig "
  LI: <Lbl> <LBody>
   Lbl: "2. "
   LBody: "Plant " <L>
    L: <LI>
     LI: <Lbl> <LBody>
      Lbl: "a. "
      LBody: "Deep "
  LI: <Lbl> <LBody>
   Lbl: "3. "
   LBody: "Water "
 H2: "Harvest "
 Table: <TR> <TR> <TR>
  TR: <TH> <TH>
   TH: <P>
    P: "Plant "
   TH: <P>
    P: "Month "
  TR: <TD> <TD>
   TD: <P>
    P: "Peas "
   TD: <P>
    P: "June "
  TR: <TD> <TD>
   TD: <P>
    P: "Leeks "
   TD: <P>
    P: "October "
 Note: <Lbl> <P>
  Lbl: "1"
  P: " Tea is served at four."
"#;
    assert_eq!(tags, want);
    let note = d.tree.order.iter().map(|id| &d.tree.nodes[id]).find(|n| n.role() == "Note").unwrap();
    assert!(note.idstr.as_deref().is_some_and(|id| !id.is_empty()), "a note has an ID");
}

#[test]
fn the_title_is_the_documents_own_or_its_title_paragraphs_or_its_first_headings() {
    assert_eq!(open(&docx(&styled("Heading1", "Chapter one"), "Property title")).title().as_deref(), Some("Property title"));
    assert_eq!(open(&form()).title().as_deref(), Some("Sign-up form"));
    assert_eq!(open(&docx(&[para(&run("An opening line.")), styled("Heading1", "Chapter  one")].concat(), "")).title().as_deref(), Some("Chapter one"));
    let untitled = open(&docx(&para(&run("Only a line.")), ""));
    assert_eq!(untitled.title(), None);
    assert_eq!(untitled.viewer_pref(b"DisplayDocTitle"), None);
}

#[test]
fn the_pdf_names_tagcraft_as_the_program_it_was_made_in() {
    let pdf = to_pdf(&form(), None).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Producer(TagCraft)") && text.contains("/Creator(TagCraft)"), "the document information names TagCraft");
}

#[test]
fn heading_levels_go_down_one_at_a_time_from_the_first() {
    let headings = |styles: &[&str]| -> Vec<String> {
        let body: String = styles.iter().map(|s| styled(s, "A heading")).collect();
        let d = open(&docx(&body, ""));
        d.tree.order.iter().map(|id| d.tree.nodes[id].role().to_string()).filter(|r| r.starts_with('H')).collect()
    };
    // headings that follow the rule keep their levels
    assert_eq!(headings(&["Heading1", "Heading2", "Heading2", "Heading1", "Heading2"]), ["H1", "H2", "H2", "H1", "H2"]);
    // a document that starts at Heading 2, and one that skips from Heading 1 to Heading 3
    assert_eq!(headings(&["Heading2", "Heading2"]), ["H1", "H1"]);
    assert_eq!(headings(&["Heading2", "Heading3", "Heading1", "Heading3", "Heading2"]), ["H1", "H2", "H1", "H2", "H2"]);
}

#[test]
fn word_files_are_known_by_their_names_and_a_file_that_is_not_one_is_refused() {
    for name in ["a.docx", "b.DOCX", "c.doc", "d.docm", "e.dotx", "f.dot", "g.dotm", "h.rtf", "i.xml"] {
        assert!(is_word(Path::new(name)), "{name}");
    }
    for name in ["a.pdf", "docx", "b.docx.pdf", "c.odt"] {
        assert!(!is_word(Path::new(name)), "{name}");
    }
    assert!(matches!(to_pdf(b"not a Word file", None), Err(WordError::Other(_))));
    assert!(!needs_password(&form()));
}

#[test]
fn a_document_that_names_no_language_is_in_the_one_most_of_its_text_is_set_in() {
    let german = r#"<w:lang w:val="de-DE"/>"#;
    let none = r#"<w:lang w:val="x-none"/>"#;
    let body = [
        para(&run_with("Ein langer Satz über den Garten im Frühling.", german)),
        para(&[run_with("Noch ein Satz. ", german), run_with("A few words.", r#"<w:lang w:val="en-GB"/>"#), run_with(" 123", none)].concat()),
    ]
    .concat();
    for styles in [styles_in(""), styles_in(none)] {
        let d = open(&docx_styled(&body, "", styles));
        assert_eq!(d.lang().as_deref(), Some("de-DE"));
        let tags = outline(&d);
        println!("{tags}");
        // the words in English are marked as English; German is the document's, and marked nowhere else
        assert!(tags.contains(r#"Span [en-GB]: "A few words.""#), "{tags}");
        assert!(tags.starts_with("Document [de-DE]: ") && tags.matches("[de-DE]").count() == 1 && !tags.contains("x-none"), "{tags}");
    }
    // a document that says its language keeps it, whatever its text is set in
    assert_eq!(open(&docx(&para(&run_with("Ein Satz.", german)), "")).lang().as_deref(), Some("en-US"));
    // Spanish sorted the old way is Spanish
    assert_eq!(open(&docx_styled(&para(&run("Una frase.")), "", styles_in(r#"<w:lang w:val="es-ES_tradnl"/>"#))).lang().as_deref(), Some("es-ES"));
    // and one that names no language anywhere has none: the checker asks for it
    assert_eq!(open(&docx_styled(&para(&run("A line.")), "", styles_in(""))).lang(), None);
}

#[test]
fn a_word_file_protected_with_a_password_opens_with_it_alone() {
    let locked = wordcraft_docx::encrypt(&form(), "open sesame").expect("the file is encrypted");
    assert!(needs_password(&locked));
    assert_eq!(to_pdf(&locked, None).err(), Some(WordError::Password));
    assert_eq!(to_pdf(&locked, Some("open sesame!")).err(), Some(WordError::WrongPassword));
    let d = PdfDoc::load(to_pdf(&locked, Some("open sesame")).expect("the password opens it"), None).expect("the PDF opens");
    assert_eq!(d.title().as_deref(), Some("Sign-up form"));
    // the PDF has no password of its own
    assert!(d.doc.trailer.get(b"Encrypt").is_err());
    // a password given for a file that has none changes nothing
    assert!(to_pdf(&form(), Some("unneeded")).is_ok());
}

#[test]
fn check_boxes_that_share_a_line_are_each_named_with_their_question_and_their_own_word() {
    let body = [
        styled("Title", "Trip request"),
        // the question is the paragraph before the boxes
        para(&run("Does the trip need insurance?")),
        para(&[run(" "), legacy_check("InsYes", false, ""), run("  Yes  "), legacy_check("InsNo", false, ""), run(" No   If yes, read the notes on insurance.")].concat()),
        // the question starts the boxes' own paragraph
        para(&[run("My teaching is arranged       "), legacy_check("TeachYes", true, ""), run(" Yes   "), legacy_check("TeachNa", false, ""), run(" Not applicable")].concat()),
        // each box stands after its word
        para(&[run("Morning "), legacy_check("Am", false, ""), run("   Afternoon "), legacy_check("Pm", true, "")].concat()),
    ];
    let d = open(&docx(&body.concat(), ""));
    assert_eq!(
        said(&d),
        [
            "Check box: Does the trip need insurance? Yes [off]",
            "Check box: Does the trip need insurance? No [off]",
            "Check box: My teaching is arranged: Yes [on]",
            "Check box: My teaching is arranged: Not applicable [off]",
            "Check box: Morning [off]",
            "Check box: Afternoon [on]",
        ]
    );
    assert_eq!(fails(&d), Vec::<String>::new());
}

// ----- Word 97-2003 files (see testdata/word/README.md) -----

#[test]
fn a_font_the_computer_lacks_is_named_with_the_font_drawn_instead() {
    // no computer has this font
    let body = para(&run_with("Set in a font nobody has.", r#"<w:rFonts w:ascii="Tagcraft Test Nowhere" w:hAnsi="Tagcraft Test Nowhere"/>"#));
    let made = make(&docx(&body, "Fonts"), None).unwrap();
    let lost = made.replaced_fonts.iter().find(|f| f.font == "Tagcraft Test Nowhere").expect("the font is named");
    assert!(!lost.drawn_in.is_empty() && !lost.same_widths, "{lost:?}");
    assert!(made.lines_may_differ());
    let line = made.fonts_line().unwrap();
    assert!(line.contains(&format!("Tagcraft Test Nowhere ({})", lost.drawn_in)), "{line}");
    let message = made.fonts_message().unwrap();
    assert!(message.contains(&format!("\n- Tagcraft Test Nowhere: drawn in {}", lost.drawn_in)), "{message}");
    assert!(message.ends_with("install the fonts and open the Word file again."), "{message}");
}

#[test]
fn a_missing_font_is_drawn_in_its_other_name_or_in_a_font_of_its_kind() {
    let line = |font: &str| para(&run_with("Beans and peas", &format!(r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}"/>"#)));
    let word = docx(&[line("Old Garden Mono"), line("Old Garden Serif")].concat(), "Fonts");
    let made = make(&word, None).unwrap();
    let drawn: Vec<(&str, &str)> = made.replaced_fonts.iter().map(|f| (f.font.as_str(), f.drawn_in.as_str())).collect();
    if wordcraft_pdf::has_font("Courier New") {
        assert!(drawn.contains(&("Old Garden Mono", "Courier New")), "{drawn:?}");
    }
    if wordcraft_pdf::has_font("Cambria") {
        assert!(drawn.contains(&("Old Garden Serif", "Cambria")), "{drawn:?}");
    }
}

#[test]
fn text_set_in_an_old_font_name_is_drawn_in_the_font_that_took_its_place() {
    // a computer with Times New Roman draws "Times" in it, as Word on Windows does, and names no
    // font as missing (a computer without it says what it drew instead)
    for (old, new) in wordcraft_pdf::OLD_FONT_NAMES {
        let body = para(&run_with("Set in a font with an old name.", &format!(r#"<w:rFonts w:ascii="{old}" w:hAnsi="{old}"/>"#)));
        let made = make(&docx(&body, "Fonts"), None).unwrap();
        if wordcraft_pdf::has_font(new) {
            assert!(!made.replaced_fonts.iter().any(|f| f.font == old), "{old}: {:?}", made.replaced_fonts);
        }
    }
}

#[test]
fn a_row_set_in_from_the_tables_edges_has_as_many_columns_as_the_other_rows() {
    // Three columns. The title row starts after the first column and ends before the last; the
    // row under it fills all three.
    let cell = |text: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>{}</w:tc>"#, para(&run(text)));
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:trPr><w:gridBefore w:val="1"/><w:gridAfter w:val="1"/></w:trPr>{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>"#,
        cell("Prices"),
        cell("Wine"),
        cell("Bottle"),
        cell("Price")
    );
    let d = open(&docx(&table, "Prices"));
    let spans: Vec<i64> = d
        .tree
        .order
        .iter()
        .filter(|id| d.tree.nodes[id].role() == "TD")
        .map(|id| match d.attr(*id, "Table", b"ColSpan") {
            Some(lopdf::Object::Integer(n)) => n,
            _ => 1,
        })
        .collect();
    assert_eq!(spans, [3, 1, 1, 1]);
    let irregular: Vec<String> = crate::checks::run(&d, crate::checks::Options::default()).issues.into_iter().filter(|i| i.msg.contains("Irregular")).map(|i| i.msg).collect();
    assert_eq!(irregular, Vec::<String>::new());
}

#[test]
fn a_character_no_font_has_is_still_read_and_is_named() {
    // U+0378 and U+0379 are no characters yet, so no font draws them
    let made = make(&docx(&para(&run("Wren \u{378}\u{379} nest")), "Birds"), None).unwrap();
    assert_eq!(made.missing, ['\u{378}', '\u{379}']);
    let message = made.missing_message().unwrap();
    assert!(message.contains("\n- Signs: \u{378} (U+0378), \u{379} (U+0379)\n"), "{message}");
    let d = PdfDoc::load(made.pdf, None).unwrap();
    assert!(outline(&d).contains(r#"P: "Wren " "\u{378}\u{379}" " nest""#), "{}", outline(&d));
    assert_eq!(fails(&d), Vec::<String>::new());
    // in a link and a list number too
    let number = numbering().replacen(r#"<w:lvlText w:val="%1."/>"#, "<w:lvlText w:val=\"\u{378}%1.\"/>", 1);
    let link = format!(r#"<w:p><w:bookmarkStart w:id="7" w:name="nest"/><w:hyperlink w:anchor="nest">{}</w:hyperlink><w:bookmarkEnd w:id="7"/></w:p>"#, run("Robin \u{379} nest"));
    let d = open(&pages::with_numbering(&docx(&[item(2, 0, "Finch"), link].concat(), "Birds"), number));
    assert!(outline(&d).contains(r#"Lbl: "\u{378}1."#) && outline(&d).contains(r#"Link: @ "Robin \u{379} nest"#), "{}", outline(&d));
    // letters are named by their script, the first twelve written out
    let letters = Made { pdf: vec![], replaced_fonts: vec![], missing: ('\u{5D0}'..='\u{5DD}').chain(['\u{9CE5}']).collect(), other_files: vec![] };
    let message = letters.missing_message().unwrap();
    assert!(message.contains("\n- Hebrew: \u{5D0} (U+05D0), ") && message.contains(" (U+05DB) and 2 more\n- Chinese characters: \u{9CE5} (U+9CE5)\n"), "{message}");
    assert_eq!(make(&docx(&para(&run("Plain words.")), "Birds"), None).unwrap().missing_message(), None);
}

#[test]
fn replaced_fonts_are_said_by_whether_the_lines_keep_their_breaks() {
    let font = |font: &str, drawn_in: &str, same_widths| ReplacedFont { font: font.into(), drawn_in: drawn_in.into(), same_widths, offered: None };
    let none = Made { pdf: vec![], replaced_fonts: vec![], missing: vec![], other_files: vec![] };
    assert_eq!((none.fonts_line(), none.fonts_message(), none.lines_may_differ()), (None, None, false));
    let same = Made { pdf: vec![], replaced_fonts: vec![font("Calibri", "Carlito", true)], missing: vec![], other_files: vec![] };
    assert!(!same.lines_may_differ());
    assert_eq!(same.fonts_line().unwrap(), "Fonts not on this computer, with the font drawn instead: Calibri (Carlito, same widths).");
    assert!(same.fonts_message().unwrap().ends_with("The lines break where they do in Word. The letters can look a little different."));
    let mixed = Made { pdf: vec![], replaced_fonts: vec![font("Calibri", "Carlito", true), font("Segoe UI", "Source Sans 3", false)], missing: vec![], other_files: vec![] };
    assert!(mixed.lines_may_differ());
    assert_eq!(mixed.fonts_line().unwrap(), "Fonts not on this computer, with the font drawn instead: Calibri (Carlito, same widths), Segoe UI (Source Sans 3).");
    let message = mixed.fonts_message().unwrap();
    assert!(message.contains("\n- Calibri: drawn in Carlito, which has the same widths\n- Segoe UI: drawn in Source Sans 3\n"), "{message}");
    // a font its publisher gives away is named with the publisher's page
    let mut aptos = font("Aptos", "Inter", false);
    aptos.offered = Some(("Microsoft".into(), "https://example.com/aptos".into()));
    let message = Made { pdf: vec![], replaced_fonts: vec![aptos], missing: vec![], other_files: vec![] }.fonts_message().unwrap();
    assert!(message.contains("\n- Aptos: drawn in Inter. Microsoft offers it at no charge: https://example.com/aptos\n"), "{message}");
}

const FORM_DOC: &[u8] = include_bytes!("testdata/word/form.doc");
const GARDEN_DOC: &[u8] = include_bytes!("testdata/word/garden.doc");
const GRANT_DOC: &[u8] = include_bytes!("testdata/word/grant-form.doc");

const NASA_DOC: &[u8] = include_bytes!("testdata/word/nasa-form-word6.doc");

#[test]
fn the_check_boxes_of_a_word_95_form_are_ticked_as_they_were() {
    let d = open(NASA_DOC);
    let boxes: Vec<bool> = crate::forms::fields(&d).into_iter().flatten().filter_map(|f| f.checked).collect();
    assert_eq!(boxes.iter().filter(|on| **on).count(), 8, "{boxes:?}");
    assert!(boxes.len() > 8, "{boxes:?}");
}

fn said(d: &PdfDoc) -> Vec<String> {
    crate::forms::fields(d)
        .into_iter()
        .flatten()
        .map(|f| {
            let state = match (f.checked, &f.value) {
                (Some(on), _) => if on { " [on]" } else { " [off]" }.to_string(),
                (None, Some(v)) => format!(" = {v}"),
                (None, None) => String::new(),
            };
            format!("{}: {}{state}", f.kind.words(), f.tu.clone().unwrap_or_default())
        })
        .collect()
}

#[test]
fn a_word_97_2003_forms_fields_become_pdf_form_fields() {
    let d = open(FORM_DOC);
    let fields = said(&d);
    println!("{}", fields.join("\n"));
    assert_eq!(
        fields,
        [
            "Text field: Your full name = Ada Lovelace",
            "Text field: Email",
            "Check box: Send me the newsletter [on]",
            "Check box: Share my address [off]",
            "Drop-down list: Colour = Green",
        ]
    );
    assert_eq!(d.lang().as_deref(), Some("en-US"));
    assert_eq!(d.title().as_deref(), Some("Sign-up form"));
    let tags = outline(&d);
    println!("{tags}");
    assert!(tags.contains(r#" P: "Name: " <Form>"#), "{tags}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_word_97_2003_files_notes_lists_tables_and_languages_are_tagged() {
    let d = open(GARDEN_DOC);
    let tags = outline(&d);
    println!("{tags}");
    assert_eq!(d.lang().as_deref(), Some("en-US"));
    for line in [
        r#"  Reference: "1""#,
        r#"  Span [fr-FR]: "Bonjour le jardin.""#,
        r#" P [fr-FR]: "Tout ce paragraphe est en français. ""#,
        // the note's own number is its label
        r#"  Lbl: "1""#,
        r#"   TH: <P>"#,
    ] {
        assert!(tags.contains(line), "{line}\n{tags}");
    }
    // a list in a list, and a table of three rows
    assert_eq!(tags.matches("\n   L: ").count() + tags.matches("\n    L: ").count(), 2, "{tags}");
    assert_eq!(tags.matches(" TR: ").count(), 3);
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_form_made_in_word_97_2003_keeps_its_page_its_table_and_its_fields() {
    let d = open(GRANT_DOC);
    // the form is one page in Word
    assert_eq!(d.pages.len(), 1);
    let fields = said(&d);
    println!("{}", fields.join("\n"));
    assert_eq!(fields.len(), 62);
    // a field's status bar text is its name
    assert_eq!(fields[0], "Text field: Enter Title of Project");
    assert_eq!(fields[1], "Check box: Check 'No' if not in response to specific Request for Application, Program Announcement, or Solicitation [off]");
    // two for each of its six questions answered with No or Yes, and eight kinds of organization
    assert_eq!(fields.iter().filter(|f| f.starts_with("Check box: ")).count(), 20);
    // The rows of the table each have their own cells: a cell says how many of the table's
    // columns it spans, and no row comes out longer or shorter than the others.
    let spanning = d.tree.order.iter().filter(|id| d.tree.nodes[id].role() == "TD" && matches!(d.attr(**id, "Table", b"ColSpan"), Some(lopdf::Object::Integer(n)) if n > 1)).count();
    assert!(spanning > 20, "{spanning} cells span columns");
    let irregular: Vec<String> = crate::checks::run(&d, crate::checks::Options::default()).issues.into_iter().filter(|i| i.msg.contains("Irregular")).map(|i| i.msg).collect();
    assert_eq!(irregular, Vec::<String>::new());
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_narrow_font_is_drawn_in_one_of_the_same_widths() {
    for (narrow, twins) in wordcraft_pdf::TWIN_FONTS {
        let body = para(&run_with("Set in a narrow font.", &format!(r#"<w:rFonts w:ascii="{narrow}" w:hAnsi="{narrow}"/>"#)));
        let made = make(&docx(&body, "Fonts"), None).unwrap();
        match made.replaced_fonts.iter().find(|f| f.font == narrow) {
            // drawn in a twin where the computer has one; with none, in Arial's letters made narrow
            Some(said) => assert!(said.same_widths && (twins.contains(&said.drawn_in.as_str()) || !twins.iter().any(|t| wordcraft_pdf::has_font(t))), "{said:?}"),
            None => assert!(wordcraft_pdf::has_font(narrow)),
        }
    }
}

#[test]
fn a_file_with_no_styles_has_its_lines_close_together() {
    let text = "<w:p><w:r><w:t>Plain words.</w:t></w:r></w:p>".repeat(3);
    let bare = [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
        ("word/document.xml", format!("<w:document {W}><w:body>{text}</w:body></w:document>")),
    ];
    let d = open(&zip(&bare));
    let tops: Vec<f64> = d.content[0].items.iter().filter(|i| i.text.contains("Plain")).map(|i| i.bbox[1]).collect();
    assert_eq!(tops.len(), 3, "{tops:?}");
    let apart = (tops[0] - tops[1]).abs();
    assert!((12.0..15.0).contains(&apart), "{apart}");
}

#[test]
fn text_of_the_far_east_is_drawn_in_a_font_made_for_its_language() {
    // the same characters, the font each asks for on no computer that has none of these
    for (asked, text, tags) in [("ＭＳ 明朝", "日本語", ["JP", "Mincho"]), ("바탕", "日本語한글", ["KR", "Batang"]), ("宋体", "日本語", ["SC", "Song"])] {
        let body = para(&run_with(text, &format!(r#"<w:rFonts w:ascii="{asked}" w:hAnsi="{asked}" w:eastAsia="{asked}"/>"#)));
        let made = make(&docx(&body, "Fonts"), None).unwrap();
        let noto = format!("Noto Serif CJK {}", tags[0]);
        if let Some(said) = made.replaced_fonts.iter().find(|f| f.font == asked && f.drawn_in != "Cambria" && wordcraft_pdf::has_font(&noto)) {
            assert!(tags.iter().any(|t| said.drawn_in.contains(t)), "{said:?}");
        }
    }
}

#[test]
fn regular_text_is_not_drawn_bold_where_only_a_fonts_bold_is_installed() {
    for font in ["Cambria", "Calibri"] {
        let body = para(&run_with("Set in the regular font.", &format!(r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}"/>"#)));
        let made = make(&docx(&body, "Fonts"), None).unwrap();
        let bold = format!("{font}-Bold");
        assert!(!made.pdf.windows(bold.len()).any(|w| w == bold.as_bytes()), "{font}: {:?}", made.replaced_fonts);
    }
}

#[test]
fn calibri_and_cambria_keep_their_widths_on_every_computer() {
    for (font, twin) in [("Calibri", "Carlito"), ("Cambria", "Caladea")] {
        for style in ["", "<w:b/>", "<w:i/>", "<w:b/><w:i/>"] {
            let body = para(&run_with("The quick brown fox.", &format!(r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}"/>{style}"#)));
            let made = make(&docx(&body, "Fonts"), None).unwrap();
            // the computer has the font, or the text is in the twin and the reader is told
            for said in &made.replaced_fonts {
                assert!(said.drawn_in == twin && said.same_widths, "{said:?}");
            }
        }
    }
}

// ----- what the pages look like -----

const CURVES_DOC: &[u8] = include_bytes!("testdata/word/curves.doc");

/// The words of a page, and how often its content draws a line, a curve and a box (`l`, `c`, `re`).
fn drawn(d: &PdfDoc, page: usize) -> (String, [usize; 3]) {
    let id = d.pages[page];
    let ops = d.doc.get_and_decode_page_content(id).expect("the page's content").operations;
    let count = |name: &str| ops.iter().filter(|o| o.operator == name).count();
    let words: Vec<String> = d.content[page].items.iter().map(|i| i.text.clone()).collect();
    (words.concat(), [count("l"), count("c"), count("re")])
}

/// A shape on a line of text: its geometry's XML, 144 by 96 points.
fn shape(geometry: &str) -> String {
    format!(
        r#"<w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="1828800" cy="1219200"/><wp:docPr id="1" name="Shape" descr="A shape"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1219200"/></a:xfrm>{geometry}<a:solidFill><a:srgbClr val="99CCFF"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}

#[test]
fn a_ready_made_shape_is_drawn_as_what_it_is_and_tagged_as_a_figure() {
    let of = |name: &str| drawn(&open(&docx(&shape(&format!(r#"<a:prstGeom prst="{name}"><a:avLst/></a:prstGeom>"#)), "Shapes")), 0).1;
    // a star of five points has ten corners and no curve; a heart is curves; a cloud, many
    let ([star, star_curves, _], [_, heart, _], [_, cloud, _]) = (of("star5"), of("heart"), of("cloud"));
    assert!(star >= 9 && star_curves == 0, "{star} lines and {star_curves} curves in a star");
    assert!(heart >= 2 && cloud > heart, "{heart} curves in a heart, {cloud} in a cloud");
    let tags = outline(&open(&docx(&shape(r#"<a:prstGeom prst="star5"><a:avLst/></a:prstGeom>"#), "Shapes")));
    assert!(tags.contains("Figure"), "{tags}");
}

/// A drawing on a line of text, 144 by 96 points, described as `alt`: `kind` names what `inner` is.
fn drawing(alt: &str, kind: &str, inner: &str) -> String {
    format!(
        r#"<w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="1828800" cy="1219200"/><wp:docPr id="1" name="Drawing" descr="{alt}"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><a:graphicData uri="{kind}">{inner}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}

/// A picture `x` points in, `w` by 96 points, with `look` as what its properties say of its look.
fn picture(alt: &str, x: u32, w: u32, look: &str) -> String {
    format!(
        r#"<pic:pic><pic:nvPicPr><pic:cNvPr id="2" name="Dots" descr="{alt}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId7"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="{}" y="0"/><a:ext cx="{}" cy="1219200"/></a:xfrm>{look}</pic:spPr></pic:pic>"#,
        x * 12700,
        w * 12700
    )
}

const PICTURE: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const SHAPE: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const GROUP: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";

/// What each Figure tag is described as, in the order of the tags.
fn figures(d: &PdfDoc) -> Vec<String> {
    fn walk(d: &PdfDoc, id: lopdf::ObjectId, out: &mut Vec<String>) {
        let n = &d.tree.nodes[&id];
        if n.role() == "Figure" {
            out.push(n.alt.clone().unwrap_or_default());
        }
        for e in n.elem_kids() {
            walk(d, e, out);
        }
    }
    let mut out = vec![];
    for r in &d.tree.roots {
        walk(d, *r, &mut out);
    }
    out
}

#[test]
fn a_picture_with_a_line_round_it_or_cut_to_a_shape_is_one_figure() {
    let line = r#"<a:ln w="76200"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:ln>"#;
    let of = |look: &str| open(&docx(&drawing("A kestrel", PICTURE, &picture("", 0, 144, look)), "Birds"));
    let plain = of("");
    let framed = of(&format!(r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{line}"#));
    let round = of(&format!(r#"<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom>{line}"#));
    for d in [&plain, &framed, &round] {
        assert_eq!(figures(d), ["A kestrel"]);
        assert_eq!(fails(d), Vec::<String>::new());
    }
    assert!(rules_on(&plain, 0).is_empty());
    // the line, six points wide, goes round the outside of the picture
    let around = rules_on(&framed, 0);
    let (left, right) = (around.iter().map(|r| r[0]).fold(f32::MAX, f32::min), around.iter().map(|r| r[2]).fold(0.0, f32::max));
    assert!(right - left > 149.0 && right - left < 158.0, "{around:?}");
    let ([_, straight, _], [_, curves, _]) = (drawn(&framed, 0).1, drawn(&round, 0).1);
    assert!(straight == 0 && curves >= 8, "{curves} curves cut the picture and draw its line");
}

#[test]
fn a_pictures_reflection_is_drawn_below_it_and_is_decoration() {
    let of = |look: &str| open(&docx(&drawing("A kestrel", PICTURE, &picture("", 0, 144, look)), "Birds"));
    let reflection = r#"<a:effectLst><a:reflection blurRad="12700" stA="38000" endPos="28000" dist="63500" dir="5400000" sy="-100000" algn="bl" rotWithShape="0"/></a:effectLst>"#;
    for cut in ["", r#"<a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom>"#] {
        let d = of(&format!("{cut}{reflection}"));
        let mut at: Vec<[f64; 4]> = d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Image).map(|i| i.bbox).collect();
        at.sort_by(|a, b| b[3].total_cmp(&a[3]));
        let (whole, strips) = at.split_first().expect("the picture");
        // each strip shows a part of the whole picture upside down, which starts five points below it
        assert!(strips.len() > 20 && strips.iter().all(|s| (whole[1] - s[3] - 5.0).abs() < 0.1), "{whole:?} {strips:?}");
        assert_eq!(figures(&d), ["A kestrel"]);
        assert_eq!(fails(&d), Vec::<String>::new());
    }
}

#[test]
fn a_groups_description_is_said_once_and_its_pictures_own_ones_too() {
    let group = |alt: &str, one: &str, two: &str| {
        let inner = format!(
            r#"<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1219200"/><a:chOff x="0" y="0"/><a:chExt cx="1828800" cy="1219200"/></a:xfrm></wpg:grpSpPr>{}{}</wpg:wgp>"#,
            picture(one, 0, 90, ""),
            picture(two, 90, 54, "")
        );
        open(&docx(&drawing(alt, GROUP, &inner), "Birds"))
    };
    let whole = group("Two kites", "", "");
    assert_eq!(figures(&whole), ["Two kites"]);
    assert_eq!(fails(&whole), Vec::<String>::new());
    assert_eq!(figures(&group("", "A kestrel", "A wren")), ["A kestrel", "A wren"]);
    assert_eq!(figures(&group("Two birds", "A kestrel", "")), ["A kestrel", "Two birds"]);
}

#[test]
fn a_shape_filled_with_a_pattern_or_a_picture_is_drawn_with_it() {
    let of = |alt: &str, fill: &str, text: &str| {
        let inner = format!(
            r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1219200"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom>{fill}<a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></wps:spPr>{text}<wps:bodyPr/></wps:wsp>"#
        );
        open(&docx(&drawing(alt, SHAPE, &inner), "Birds"))
    };
    let images = |d: &PdfDoc| d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Image).count();
    let pattern = r#"<a:pattFill prst="wdUpDiag"><a:fgClr><a:srgbClr val="003399"/></a:fgClr><a:bgClr><a:srgbClr val="FFFFFF"/></a:bgClr></a:pattFill>"#;
    let photo = r#"<a:blipFill><a:blip r:embed="rId7"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#;
    for fill in [pattern, photo] {
        let d = of("A pond", fill, "");
        assert_eq!((images(&d), figures(&d)), (1, vec!["A pond".to_string()]), "{fill}");
        assert_eq!(fails(&d), Vec::<String>::new());
        // behind text it is decoration, and the text is read
        let d = of("", fill, &format!("<wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx>", para(&run("Heron"))));
        assert_eq!((images(&d), figures(&d)), (1, vec![]), "{fill}");
        assert!(outline(&d).contains("Heron"), "{}", outline(&d));
        assert_eq!(fails(&d), Vec::<String>::new());
    }
}

#[test]
fn a_bullet_that_is_a_picture_is_drawn_as_one_and_read_as_a_bullet() {
    let d = open(&docx(&[item(4, 0, "Wren"), item(4, 0, "Finch")].concat(), "Birds"));
    let pictures: Vec<[f32; 4]> = d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Image).map(|i| i.bbox.map(|v| v as f32)).collect();
    assert_eq!(pictures.len(), 2, "{pictures:?}");
    // it stands on the line the letters stand on, a little above where their tails may reach
    let wren = place_of(&d, 0, "Wren");
    assert!(pictures[0][2] < wren.0 && (0.0..4.0).contains(&(pictures[0][1] - wren.1)), "{pictures:?} {wren:?}");
    let tags = outline(&d);
    assert!(tags.contains("LBody") && !tags.contains("Figure"), "{tags}");
    assert_eq!(tags.matches(" Lbl:").count(), 2, "{tags}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_shapes_line_of_two_lines_is_drawn_as_two() {
    let of = |kind: &str| drawn(&open(&docx(&shape(&format!(r#"<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom><a:ln w="76200"{kind}><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln>"#)), "Birds")), 0).1[1];
    let (one, two) = (of(""), of(r#" cmpd="dbl""#));
    assert!(two > one, "{one} curves in one line, {two} in two");
}

#[test]
fn a_shape_drawn_by_its_points_in_a_doc_file_is_not_a_box() {
    // three curves, as LibreOffice writes them to a .doc file: one is still a curve there
    let (words, [lines, curves, _]) = drawn(&open(CURVES_DOC), 0);
    assert!(words.contains("Shape 3"), "{words}");
    assert!(lines + curves > 26, "{lines} lines and {curves} curves");
}

#[test]
fn a_shape_drawn_by_its_points_in_an_older_docx_keeps_its_arcs_its_formulas_and_its_text() {
    let shape = |attributes: &str, inner: &str| {
        let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        let body = para(&format!(
            r##"<w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:w="{w}"><v:shape style="width:144pt;height:96pt" coordsize="1000,1000" fillcolor="#9cf" {attributes}>{inner}</v:shape></w:pict></w:r>"##
        ));
        drawn(&open(&docx(&body, "Shapes")), 0)
    };
    // (the page's own edge counts for three lines) a triangle whose top is given by a formula over an adjust value; the upper half of an ellipse
    let (_, [lines, ..]) = shape(r#"adj="300" path="m,1000l@0,,1000,1000xe""#, r##"<v:formulas><v:f eqn="val #0"/></v:formulas>"##);
    assert!((5..=7).contains(&lines), "{lines} lines in a triangle, its filling and its outline");
    let (_, [lines, ..]) = shape(r#"path="wr,,1000,1000,,500,1000,500xe""#, "");
    assert!(lines > 20, "{lines} lines in half an ellipse");
    // text stands in the outline, not in a box in its place
    let words = "<v:textbox><w:txbxContent><w:p><w:r><w:t>Inside</w:t></w:r></w:p></w:txbxContent></v:textbox>";
    let (text, [lines, ..]) = shape(r#"path="wr,,1000,1000,,500,1000,500xe""#, words);
    assert!(text.contains("Inside") && lines > 20, "{text}, {lines} lines");
}

#[test]
fn the_text_after_a_number_kept_from_word_6_stands_right_after_it() {
    // "Number 1." is wider than its room, and the paragraph's next tab stop is four inches on
    let from = |list: u32| {
        let ppr = format!(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{list}"/></w:numPr><w:tabs><w:tab w:val="left" w:pos="5760"/></w:tabs>"#);
        let d = open(&docx(&para_with(&run("Finger"), &ppr), "Numbers"));
        d.content[0].items.iter().find(|i| i.text.contains("Finger")).expect("the text").bbox[0]
    };
    let kept = from(3);
    assert!((110.0..150.0).contains(&kept), "{kept}");
    // a list of today's Word goes on to where the text of its other lines starts
    assert!((from(2) - 108.0).abs() < 1.0, "{}", from(2));
}

/// Where the text `words` starts on page `page` (left, bottom), and the page has it once.
fn place_of(d: &PdfDoc, page: usize, words: &str) -> (f32, f32) {
    let found: Vec<_> = d.content[page].items.iter().filter(|i| i.text.contains(words)).collect();
    assert_eq!(found.len(), 1, "{words:?} on page {page}");
    (found[0].bbox[0] as f32, found[0].bbox[1] as f32)
}

#[test]
fn the_paragraphs_of_a_text_frame_stand_one_below_the_other_where_the_frame_is() {
    // two inches wide, an inch from the page's left edge, a quarter inch above the text after it
    let framed = |text: &str, wrap: &str, y: i32| {
        para_with(&run(text), &format!(r#"<w:framePr w:w="2880" w:hSpace="180" w:wrap="{wrap}" w:vAnchor="text" w:hAnchor="page" w:x="1441" w:y="{y}"/>"#))
    };
    let two = |wrap: &str, y: i32| format!("{}{}", framed("Kestrel", wrap, y), framed("Falcon", wrap, y));
    let at_top = open(&docx(&[two("around", -360), para(&run("Sparrow"))].concat(), "Birds"));
    let [first, second, after] = ["Kestrel", "Falcon", "Sparrow"].map(|w| place_of(&at_top, 0, w));
    assert!((first.0 - 72.0).abs() < 1.0 && (second.0 - 72.0).abs() < 1.0, "{first:?} {second:?}");
    assert!((9.0..40.0).contains(&(first.1 - second.1)), "{first:?} {second:?}");
    assert!((first.1 - after.1 - 18.0).abs() < 1.0, "up into the margin: {first:?} {after:?}");
    assert!(after.0 > 72.0 + 144.0, "beside the frame: {after:?}");
    let order = outline(&at_top);
    assert!(order.find("Kestrel") < order.find("Falcon") && order.find("Falcon") < order.find("Sparrow"), "{order}");
    assert_eq!(fails(&at_top), Vec::<String>::new());
    // nothing goes beside this one
    let above = open(&docx(&[para(&run("Wren")), two("notBeside", 120), para(&run("Sparrow"))].concat(), "Birds"));
    let [wren, first, second, after] = ["Wren", "Kestrel", "Falcon", "Sparrow"].map(|w| place_of(&above, 0, w));
    assert!(wren.1 > first.1 && first.1 > second.1 && second.1 > after.1, "{wren:?} {first:?} {second:?} {after:?}");
    assert!((after.0 - 72.0).abs() < 1.0, "{after:?}");
    // in a table's cell
    let cell = format!(r#"<w:tbl><w:tblPr><w:tblW w:w="9000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="9000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="9000" w:type="dxa"/></w:tcPr>{}{}</w:tc></w:tr></w:tbl>"#, two("around", 0), para(&run("Sparrow")));
    let inside = open(&docx(&[cell, para(&run("Wren"))].concat(), "Birds"));
    let [first, second] = ["Kestrel", "Falcon"].map(|w| place_of(&inside, 0, w));
    assert!(first.1 - second.1 > 9.0, "{first:?} {second:?}");
}

#[test]
fn a_text_frame_stays_on_the_page_of_the_paragraph_after_it() {
    let line = |n: usize| para_with(&run(&format!("Line{n}.")), r#"<w:spacing w:before="0" w:after="0" w:line="720" w:lineRule="exact"/>"#);
    // 648 points of page: seventeen lines of 36 leave one, and the frame is two high
    let lines: String = (0..17).map(line).collect();
    let frame = para_with(&run("Kestrel"), r#"<w:framePr w:w="2880" w:h="1440" w:hRule="exact" w:wrap="around" w:vAnchor="text" w:hAnchor="page" w:x="1441" w:y="1"/>"#);
    let d = open(&docx(&[lines, frame, para(&run("Sparrow"))].concat(), "Birds"));
    assert_eq!(d.content.len(), 2);
    let (frame, after) = (place_of(&d, 1, "Kestrel"), place_of(&d, 1, "Sparrow"));
    assert!((frame.1 - after.1).abs() < 1.0 && after.0 > 216.0, "{frame:?} {after:?}");
}

/// An equation: x = (-b ± √(b² - 4ac)) / 2a, its root sign as tall as what is under it.
fn roots() -> String {
    let r = |t: &str| format!(r#"<m:r><m:t xml:space="preserve">{t}</m:t></m:r>"#);
    let square = format!("<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>", r("b"), r("2"));
    let root = format!(r#"<m:rad><m:radPr><m:degHide m:val="1"/></m:radPr><m:deg/><m:e>{square}{}</m:e></m:rad>"#, r("-4ac"));
    format!(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{}<m:f><m:num>{}{root}</m:num><m:den>{}</m:den></m:f></m:oMath>"#,
        r("x="),
        r("-b±"),
        r("2a")
    )
}

#[test]
fn an_equation_is_a_formula_that_says_itself_in_one_line() {
    let d = open(&docx(&para(&format!("{}{}{}", run("The roots are "), roots(), run(" for any of them."))), "Roots"));
    let formulas: Vec<_> = d.tree.order.iter().filter(|id| d.tree.nodes[id].role() == "Formula").collect();
    assert_eq!(formulas.len(), 1, "{}", outline(&d));
    assert_eq!(d.tree.nodes[formulas[0]].alt.as_deref(), Some("x=(-b±√(b²-4ac))/(2a)"));
    // the root sign is drawn once, and nothing is drawn in place of a space
    let (words, _) = drawn(&d, 0);
    assert_eq!(words.matches('√').count(), 1, "{words}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_page_break_at_a_sections_end_makes_no_empty_page() {
    let page_break = r#"<w:r><w:br w:type="page"/></w:r>"#;
    let section = r#"<w:sectPr><w:type w:val="nextPage"/><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#;
    let mark = r#"<w:bookmarkStart w:id="7" w:name="here"/><w:bookmarkEnd w:id="7"/>"#;
    for (what, inner) in [("nothing", ""), ("a bookmark", mark)] {
        let body = [para(&run("One")), para(page_break), para_with(inner, section), para(&run("Two"))].concat();
        let d = open(&docx(&body, "Two pages"));
        assert_eq!(d.pages.len(), 2, "the section ends with {what}");
        assert!(drawn(&d, 1).0.contains("Two"));
    }
    // a line that starts with a break to the next page stays where it is, at the page's end
    let d = open(&docx(&[para(&run("One")), para(&format!("{page_break}{}", run("Two")))].concat(), "Two pages"));
    assert_eq!(d.pages.len(), 2);
}

#[test]
fn a_page_breaks_paragraph_mark_goes_on_the_next_page_where_the_file_asks_for_it() {
    // a page of five lines, all taken: the break's own line doesn't fit
    let line = r#"<w:spacing w:before="0" w:after="0" w:line="400" w:lineRule="exact"/>"#;
    let section = r#"<w:sectPr><w:type w:val="nextPage"/><w:pgSz w:w="12240" w:h="4880"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#;
    let mut body: String = ["One", "Two", "Three", "Four", "Five"].iter().map(|t| para_with(&run(t), line)).collect();
    body.push_str(&para_with(r#"<w:r><w:br w:type="page"/></w:r>"#, line));
    body.push_str(&para_with(&run("Next page"), &format!("{line}{section}")));
    body.push_str(&para(&run("Last")));
    let pages = |compat: &str| open(&docx_set(&body, "Pages", styles(), &format!("<w:compat>{compat}</w:compat>"))).pages.len();
    assert_eq!(pages("<w:splitPgBreakAndParaMark/>"), 3, "the break ends the full page");
    assert_eq!(pages(r#"<w:splitPgBreakAndParaMark w:val="0"/>"#), 4, "the break and its mark take a page");
}

/// The boxes (left, bottom, right, top) of the lines and shapes drawn on page `page`.
fn rules_on(d: &PdfDoc, page: usize) -> Vec<[f32; 4]> {
    d.content[page].items.iter().filter(|i| i.kind == crate::content::Kind::Path).map(|i| i.bbox.map(|v| v as f32)).collect()
}

/// Whether one of `lines` runs from corner to corner of the box given, within a point and a half.
fn runs(lines: &[[f32; 4]], at: [f32; 4]) -> bool {
    lines.iter().any(|l| l.iter().zip(at).all(|(a, b)| (a - b).abs() < 1.5))
}

#[test]
fn a_gutter_is_at_the_top_or_the_right_where_the_file_says_so() {
    let body = format!(r#"{}<w:p><w:pPr><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="720"/>GUTTER</w:sectPr></w:pPr></w:p>"#, para(&run("Kestrel")));
    let at = |right: &str, settings: &str| place_of(&open(&docx_set(&body.replace("GUTTER", right), "Birds", styles(), settings)), 0, "Kestrel");
    let left = at("", "");
    let top = at("", "<w:gutterAtTop/>");
    let right = at("<w:rtlGutter/>", "");
    assert!((left.0 - 108.0).abs() < 1.0 && (right.0 - 72.0).abs() < 1.0, "{left:?} {right:?}");
    assert!((top.0 - 72.0).abs() < 1.0 && (left.1 - top.1 - 36.0).abs() < 0.1, "{left:?} {top:?}");
}

#[test]
fn borders_of_several_lines_and_the_line_between_paragraphs_are_drawn() {
    let bordered = |text: &str| {
        let line = |side: &str, style: &str| format!(r#"<w:{side} w:val="{style}" w:sz="24" w:space="4" w:color="000000"/>"#);
        para_with(&run(text), &format!("<w:pBdr>{}{}</w:pBdr>", line("bottom", "thickThinSmallGap"), line("between", "single")))
    };
    let d = open(&docx(&[bordered("Wren"), bordered("Finch"), para(&run("Sparrow"))].concat(), "Birds"));
    let lines = rules_on(&d, 0);
    let mut heights: Vec<(f32, f32)> = lines.iter().filter(|l| l[2] - l[0] > 300.0).map(|l| ((l[1] + l[3]) / 2.0, l[3] - l[1])).collect();
    heights.sort_by(|a, b| b.0.total_cmp(&a.0));
    let [wren, finch, sparrow] = ["Wren", "Finch", "Sparrow"].map(|w| place_of(&d, 0, w).1);
    // one line between the two, then a thick one above a thin one below them
    assert_eq!(heights.len(), 3, "{heights:?}");
    assert!(wren > heights[0].0 && heights[0].0 > finch && finch > heights[1].0 && heights[2].0 > sparrow, "{heights:?}");
    assert!((heights[1].0 - heights[2].0 - 2.625).abs() < 0.1, "{heights:?}");
}

#[test]
fn a_shaded_paragraphs_background_does_not_cover_the_words_above_it() {
    let shaded = |text: &str| {
        let line = r#"<w:between w:val="single" w:sz="24" w:space="4" w:color="000000"/>"#;
        para_with(&run(text), &format!(r#"<w:pBdr>{line}</w:pBdr><w:shd w:val="clear" w:color="auto" w:fill="D9D9D9"/>"#))
    };
    let d = open(&docx(&[shaded("Wren"), shaded("Finch")].concat(), "Birds"));
    for word in ["Wren", "Finch"] {
        let y = place_of(&d, 0, word).1 + 1.0;
        let behind = rules_on(&d, 0).into_iter().filter(|l| l[2] - l[0] > 300.0 && l[1] < y && y < l[3]).count();
        assert_eq!(behind, 1, "{word}: {:?}", rules_on(&d, 0));
    }
}

#[test]
fn page_borders_stand_where_the_file_measures_them_from() {
    let bordered = |options: &str, pages: usize| {
        let side = |s: &str| format!(r#"<w:{s} w:val="single" w:sz="8" w:space="10" w:color="000000"/>"#);
        let borders = format!("<w:pgBorders{options}>{}</w:pgBorders>", ["top", "left", "bottom", "right"].map(side).concat());
        let body = vec![para(&run("Kestrel")); pages].join(&para(r#"<w:r><w:br w:type="page"/></w:r>"#));
        let size = r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>"#;
        // the section the body ends with follows on an empty page of its own
        open(&docx(&format!(r#"{body}<w:p><w:pPr><w:sectPr>{size}{borders}</w:sectPr></w:pPr></w:p>"#), "Birds"))
    };
    // ten points and half a line's width out from the text, an inch in on every side
    let text = bordered("", 1);
    assert!(runs(&rules_on(&text, 0), [61.5, 61.0, 61.5, 731.0]), "{:?}", rules_on(&text, 0));
    // ten points in from the page's edge
    let page = bordered(r#" w:offsetFrom="page""#, 1);
    assert!(runs(&rules_on(&page, 0), [10.0, 10.0, 10.0, 782.0]), "{:?}", rules_on(&page, 0));
    let first = bordered(r#" w:display="firstPage""#, 2);
    assert!(!rules_on(&first, 0).is_empty() && rules_on(&first, 1).is_empty());
    let others = bordered(r#" w:display="notFirstPage""#, 2);
    assert!(rules_on(&others, 0).is_empty() && !rules_on(&others, 1).is_empty());
    assert_eq!(fails(&text), Vec::<String>::new());
}

#[test]
fn cells_that_stand_apart_have_borders_of_their_own_inside_the_tables() {
    let side = |s: &str| format!(r#"<w:{s} w:val="single" w:sz="4" w:space="0" w:color="000000"/>"#);
    let borders = ["top", "left", "bottom", "right", "insideH", "insideV"].map(side).concat();
    let cell = |text: &str, more: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="2700" w:type="dxa"/>{more}</w:tcPr>{}</w:tc>"#, para(&run(text)));
    let row = |a: &str, b: &str| format!("<w:tr>{a}{b}</w:tr>");
    let line = r#"<w:tcBorders><w:tl2br w:val="single" w:sz="4" w:space="0" w:color="000000"/></w:tcBorders>"#;
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="6000" w:type="dxa"/><w:tblCellSpacing w:w="100" w:type="dxa"/><w:tblBorders>{borders}</w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>{}{}</w:tbl>"#,
        row(&cell("Wren", line), &cell("Finch", "")),
        row(&cell("Robin", ""), &cell("Heron", ""))
    );
    let d = open(&docx(&[table, para(&run("Sparrow"))].concat(), "Birds"));
    let lines = rules_on(&d, 0);
    let upright: Vec<f32> = {
        let mut xs: Vec<f32> = lines.iter().filter(|l| l[2] - l[0] < 1.0).map(|l| (l[0] + l[2]) / 2.0).collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() < 0.6);
        xs
    };
    // the table's edge, then each cell's two sides: ten points between two cells and at the edges
    assert_eq!(upright.len(), 6, "{upright:?}");
    let from_left: Vec<f32> = upright.iter().map(|x| x - upright[0]).collect();
    for (x, expected) in from_left.iter().zip([0.0, 10.0, 145.0, 155.0, 290.0, 300.0]) {
        assert!((x - expected).abs() < 0.8, "{from_left:?}");
    }
    let wren = place_of(&d, 0, "Wren");
    let slant = lines.iter().find(|l| l[2] - l[0] > 100.0 && l[3] - l[1] > 5.0).expect("a line from corner to corner");
    assert!((slant[0] - upright[1]).abs() < 1.0 && (slant[2] - upright[2]).abs() < 1.0, "{slant:?}");
    assert!(slant[1] < wren.1 + 4.0 && slant[3] > wren.1, "{slant:?} {wren:?}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_line_between_rows_is_in_the_lower_ones_room_and_the_last_in_the_last_rows() {
    let line = |side: &str, size: u32| format!(r#"<w:{side} w:val="single" w:sz="{size}" w:space="0" w:color="000000"/>"#);
    let borders = ["top", "left", "bottom", "right", "insideH", "insideV"].map(|s| line(s, 24)).concat();
    let cell = |text: &str, more: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="2700" w:type="dxa"/><w:tcBorders>{more}</w:tcBorders></w:tcPr>{}</w:tc>"#, para(&run(text)));
    // the middles of the three lines and the bottoms of the four words, down from the first line's
    let birds = |more: [&str; 4], seen: usize| {
        let [wren, finch, robin, heron] = [0, 1, 2, 3].map(|i| cell(["Wren", "Finch", "Robin", "Heron"][i], more[i]));
        let table = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="5400" w:type="dxa"/><w:tblBorders>{borders}</w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="2700"/><w:gridCol w:w="2700"/></w:tblGrid><w:tr>{wren}{finch}</w:tr><w:tr>{robin}{heron}</w:tr></w:tbl>"#
        );
        let d = open(&docx(&[table, para(&run("Sparrow"))].concat(), "Birds"));
        // only the lines at the left edge: the first column's
        let words = ["Wren", "Finch", "Robin", "Heron"].map(|w| place_of(&d, 0, w));
        let mut ys: Vec<f32> = rules_on(&d, 0).iter().filter(|l| l[2] - l[0] > 100.0 && l[0] < words[0].0).map(|l| (l[1] + l[3]) / 2.0).collect();
        ys.sort_by(|a, b| b.total_cmp(a));
        ys.dedup_by(|a, b| (*a - *b).abs() < 0.1);
        assert_eq!(ys.len(), seen, "{ys:?}");
        ([ys[0] - ys[1], ys[0] - ys[seen - 1]], words.map(|w| ys[0] - w.1))
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.1;
    let (lines, words) = birds([""; 4], 3);
    // each row's text is as far below the line over it, and the lines are a row's text and line apart
    assert!(near(words[2] - lines[0], words[0]) && near(lines[1], 2.0 * lines[0]), "{lines:?} {words:?}");
    // a wider line over one cell makes room in the whole row
    let (wide, moved) = birds(["", "", "", &line("top", 48)], 3);
    assert!(near(moved[2], words[2] + 3.0) && near(moved[3], moved[2]) && near(wide[1], lines[1] + 3.0), "{wide:?} {moved:?}");
    // where cells say they have no line over them, there is none, nor room for one
    let none = r#"<w:top w:val="nil"/>"#;
    let (closer, raised) = birds(["", "", none, none], 2);
    assert!(near(raised[2], words[2] - 3.0) && near(closer[1], lines[1] - 3.0), "{closer:?} {raised:?}");
}

#[test]
fn a_placed_table_taller_than_the_page_starts_where_it_is_placed() {
    let first = |down: u32| {
        let row = |n: u32| format!(r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="2700" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr>"#, para(&run(&format!("Bird {n}."))));
        let rows: String = (1..=80).map(row).collect();
        let table = format!(
            r#"<w:tbl><w:tblPr><w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" w:tblpY="{down}"/><w:tblW w:w="2700" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="2700"/></w:tblGrid>{rows}</w:tbl>"#
        );
        place_of(&open(&docx(&[para(&run("Sparrow")), table, para(&run("Kestrel"))].concat(), "Birds")), 0, "Bird 1.").1
    };
    let (near, far) = (first(1), first(1001));
    assert!((near - far - 50.0).abs() < 0.2, "{near} {far}");
}

#[test]
fn marks_of_any_script_are_east_asian_where_the_run_says_so() {
    let of = |hint: &str| {
        let fonts = format!(r#"<w:rFonts w:ascii="Cambria" w:hAnsi="Cambria" w:eastAsia="Calibri" {hint}/><w:lang w:bidi="he-IL"/>"#);
        let d = open(&docx(&para(&run_with("Wren \u{201C}\u{201D}\u{201D} Wren", &fonts)), "Birds"));
        assert_eq!(fails(&d), Vec::<String>::new());
        let (mut left, mut right) = (f64::MAX, 0.0f64);
        for i in d.content[0].items.iter().filter(|i| !i.text.trim().is_empty()) {
            (left, right) = (left.min(i.bbox[0]), right.max(i.bbox[2]));
        }
        right - left
    };
    // three marks as wide as Calibri's, not as Cambria's; the letters stay
    let (plain, hinted) = (of(""), of(r#"w:hint="eastAsia""#));
    assert!(hinted > plain + 1.0 && hinted < plain + 2.0, "{plain} {hinted}");
}

#[test]
fn space_given_in_lines_alone_is_kept() {
    let of = |spacing: &str| {
        let d = open(&docx(&[para(&run("Wren")), para_with(&run("Finch"), &format!("<w:spacing {spacing}/>"))].concat(), "Birds"));
        place_of(&d, 0, "Wren").1 - place_of(&d, 0, "Finch").1
    };
    let (none, two, both) = (of(r#"w:before="0""#), of(r#"w:beforeLines="200""#), of(r#"w:beforeLines="200" w:before="240""#));
    // the larger of it and the eight points after the paragraph above
    assert!((two - none - 16.0).abs() < 0.1 && (both - none - 4.0).abs() < 0.1, "{none} {two} {both}");
}

#[test]
fn a_booklets_pages_are_the_halves_of_its_sheets() {
    let sized = |w: u32, h: u32, setting: &str| {
        let section = format!(r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="{w}" w:h="{h}"/><w:pgMar w:top="1440" w:right="720" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:pPr></w:p>"#);
        let break_after = r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#;
        let d = open(&docx_set(&[para(&run("Wren")), break_after.to_string(), para(&run("Finch")), section].concat(), "Birds", styles(), setting));
        let page = crate::checks::inherited_rect(&d, d.doc.get_dictionary(d.pages[0]).expect("a page"), b"MediaBox").expect("its size");
        ((page[2] - page[0]).round(), (page[3] - page[1]).round(), place_of(&d, 0, "Wren").0.round(), place_of(&d, 1, "Finch").0.round())
    };
    assert_eq!(sized(15840, 12240, ""), (792.0, 612.0, 72.0, 72.0));
    // the margin at the fold is the left one: on the right of the second page
    assert_eq!(sized(15840, 12240, "<w:bookFoldPrinting/>"), (396.0, 612.0, 72.0, 36.0));
    assert_eq!(sized(12240, 15840, "<w:printTwoOnOne/>"), (612.0, 396.0, 72.0, 72.0));
}

#[test]
fn justified_chinese_and_japanese_lines_reach_the_margin() {
    let fonts = r#"<w:rFonts w:ascii="Noto Sans CJK JP" w:hAnsi="Noto Sans CJK JP" w:eastAsia="Noto Sans CJK JP"/>"#;
    if !wordcraft_pdf::has_font("Noto Sans CJK JP") {
        return;
    }
    let ends = |text: &str| {
        let d = open(&docx(&para_with(&run_with(&text.repeat(12), fonts), r#"<w:jc w:val="both"/>"#), "Birds"));
        let mut lines: Vec<(f64, f64)> = vec![];
        for i in &d.content[0].items {
            match lines.iter_mut().find(|l| (l.0 - i.bbox[1]).abs() < 3.0) {
                Some(l) => l.1 = l.1.max(i.bbox[2]),
                None => lines.push((i.bbox[1], i.bbox[2])),
            }
        }
        lines.into_iter().map(|l| l.1).collect::<Vec<_>>()
    };
    let lines = ends("「彼は言った。」『鳥、』Wrenの");
    let (last, full) = lines.split_last().expect("lines");
    assert!(full.len() > 2 && full.iter().all(|x| (x - 540.0).abs() < 1.5) && *last < 541.0, "{lines:?}");
}

#[test]
fn a_full_stop_that_does_not_fit_hangs_past_the_margin() {
    let fonts = r#"<w:rFonts w:ascii="Noto Sans CJK JP" w:hAnsi="Noto Sans CJK JP" w:eastAsia="Noto Sans CJK JP"/><w:sz w:val="24"/>"#;
    if !wordcraft_pdf::has_font("Noto Sans CJK JP") {
        return;
    }
    // 39 characters of twelve points fill the line
    let end = |ppr: &str| {
        let text = format!("{}\u{3002}Finch", "\u{3042}".repeat(39));
        let d = open(&docx(&para_with(&run_with(&text, fonts), ppr), "Birds"));
        d.content[0].items.iter().map(|i| i.bbox[2]).fold(0.0, f64::max)
    };
    let (hangs, not) = (end(""), end(r#"<w:overflowPunct w:val="0"/>"#));
    assert!(hangs > 541.0 && hangs < 553.0 && not < 541.0, "{hangs} {not}");
}

#[test]
fn text_fills_the_width_the_file_gives_it() {
    let across = |inner: &str| {
        let d = open(&docx(&para(inner), "Birds"));
        let on = |i: &&crate::content::Item| i.kind != crate::content::Kind::Path && !i.text.trim().is_empty();
        let ends = d.content[0].items.iter().filter(on).fold((f64::MAX, 0.0f64), |(a, b), i| (a.min(i.bbox[0]), b.max(i.bbox[2])));
        assert!(d.content[0].items.iter().filter(on).all(|i| (i.bbox[1] - d.content[0].items[0].bbox[1]).abs() < 4.0), "on one line");
        ends.1 - ends.0
    };
    let fit = |twips: u32, id: u32| format!(r#"<w:fitText w:val="{twips}" w:id="{id}"/>"#);
    let own = across(&run("Wren and Finch"));
    for (what, twips) in [("wider", 4000), ("narrower", 800)] {
        let one = across(&run_with("Wren and Finch", &fit(twips, 7)));
        // two runs that share a number fill it together
        let two = across(&[run_with("Wren and", &fit(twips, 7)), run_with(" Finch", &format!("<w:b/>{}", fit(twips, 7)))].concat());
        let wanted = f64::from(twips) / 20.0;
        assert!((own - wanted).abs() > 20.0 && (one - wanted).abs() < 1.0 && (two - wanted).abs() < 1.0, "{what}: {own} {one} {two}");
    }
}

#[test]
fn a_cells_text_fills_the_cell_where_the_file_says_so() {
    let table = |fit: &str, text: &str| {
        format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="3000" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblCellMar><w:left w:w="100" w:type="dxa"/><w:right w:w="100" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/>{fit}</w:tcPr>{}</w:tc></w:tr></w:tbl>"#,
            para(&run(text))
        )
    };
    for text in ["Wren", "Wren and Finch and Robin and Heron and Sparrow and Kestrel"] {
        let d = open(&docx(&[table("<w:tcFitText/>", text), para("")].concat(), "Birds"));
        let words: Vec<_> = d.content[0].items.iter().filter(|i| !i.text.trim().is_empty()).collect();
        let (left, right) = words.iter().fold((f64::MAX, 0.0f64), |(a, b), i| (a.min(i.bbox[0]), b.max(i.bbox[2])));
        assert!((right - left - 140.0).abs() < 1.5, "{text}: {left} {right}");
        assert!(words.iter().all(|i| (i.bbox[1] - words[0].bbox[1]).abs() < 1.0), "{text} on one line");
    }
}

#[test]
fn japanese_lines_start_with_the_characters_the_file_allows() {
    let fonts = r#"<w:rFonts w:ascii="Noto Sans CJK JP" w:hAnsi="Noto Sans CJK JP" w:eastAsia="Noto Sans CJK JP"/><w:sz w:val="24"/>"#;
    if !wordcraft_pdf::has_font("Noto Sans CJK JP") {
        return;
    }
    // 39 characters fill the line; the 40th is a small one, a long mark or a letter the file names
    let full = |next: &str, settings: &str| {
        let text = format!("{}{next}{}", "\u{3042}".repeat(39), "\u{3044}".repeat(5));
        let d = open(&docx_set(&para(&run_with(&text, fonts)), "Birds", styles(), settings));
        d.content[0].items.iter().map(|i| i.bbox[2]).fold(0.0, f64::max) > 535.0
    };
    assert!(full("\u{3063}", "") && full("\u{30FC}", ""), "a line may start with them");
    assert!(!full("\u{3063}", "<w:strictFirstAndLastChars/>") && !full("\u{30FC}", "<w:strictFirstAndLastChars/>"));
    let own = r#"<w:noLineBreaksAfter w:lang="ja-JP" w:val="("/><w:noLineBreaksBefore w:lang="ja-JP" w:val="\u{5C71}"/>"#.replace("\\u{5C71}", "\u{5C71}");
    assert!(full("\u{5C71}", "") && !full("\u{5C71}", &own) && full("\u{3063}", &own));
}

#[test]
fn space_before_goes_after_a_page_break_where_the_file_says_so() {
    let top = |setting: &str| {
        let next = para_with(&run("Finch"), r#"<w:pageBreakBefore/><w:spacing w:before="480"/>"#);
        // as before Word 2013, which leaves it out by itself
        let compat = format!(r#"<w:compat>{setting}<w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="12"/></w:compat>"#);
        place_of(&open(&docx_set(&[para(&run("Wren")), next].concat(), "Birds", styles(), &compat)), 1, "Finch").1
    };
    let (kept, left_out) = (top(""), top("<w:suppressSpBfAfterPgBrk/>"));
    assert!((left_out - kept - 16.0).abs() < 0.1 || (left_out - kept - 24.0).abs() < 0.1, "{kept} {left_out}");
}

#[test]
fn a_hanging_indent_is_no_tab_stop_where_the_file_says_so() {
    let across = |setting: &str| {
        let p = para_with("<w:r><w:t>Wren</w:t></w:r><w:r><w:tab/><w:t>Finch</w:t></w:r>", r#"<w:ind w:left="1000" w:hanging="1000"/>"#);
        let d = open(&docx_set(&p, "Birds", styles(), &format!("<w:compat>{setting}</w:compat>")));
        // where the line ends: the words and the tab between them are one piece of text
        d.content[0].items.iter().find(|i| i.text.contains("Finch")).map(|i| i.bbox[2]).unwrap()
    };
    // the indent, 50 points in, or else the page's own stop, 36 points on
    let (indent, stop) = (across(""), across("<w:noTabHangInd/>"));
    assert!((indent - stop - 14.0).abs() < 0.1, "{indent} {stop}");
}

#[test]
fn columns_are_evened_out_unless_the_file_leaves_them_as_they_fill() {
    let last_across = |setting: &str| {
        let lines: String = ["Wren", "Finch", "Robin", "Heron"].iter().map(|w| para(&run(w))).collect();
        let end = |cols: &str| {
            format!(r#"<w:p><w:pPr><w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>{cols}</w:sectPr></w:pPr></w:p>"#)
        };
        // the text after the columns goes on under them, on the same page
        let (two, after) = (end(r#"<w:cols w:num="2" w:space="720"/>"#), [para(&run("Kestrel")), end("")].concat());
        let d = open(&docx_set(&[lines, two, after].concat(), "Birds", styles(), &format!("<w:compat>{setting}</w:compat>")));
        place_of(&d, 0, "Heron").0
    };
    assert!(last_across("") > 300.0 && last_across("<w:noColumnBalance/>") < 100.0, "{} {}", last_across(""), last_across("<w:noColumnBalance/>"));
}

#[test]
fn a_tables_rows_say_where_it_stands_across_the_page() {
    let left = |jc: &str| {
        let row = |text: &str| format!(r#"<w:tr><w:trPr>{jc}</w:trPr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr>"#, para(&run(text)));
        let table = format!(r#"<w:tbl><w:tblPr><w:tblW w:w="3000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid>{}{}</w:tbl>"#, row("Wren"), row("Finch"));
        let d = open(&docx(&[table, para("")].concat(), "Birds"));
        (place_of(&d, 0, "Wren").0, place_of(&d, 0, "Finch").0)
    };
    let (plain, centred) = (left(""), left(r#"<w:jc w:val="center"/>"#));
    // half of what the page's text has beside it, the margin outside the text's edge taken back
    assert!((centred.0 - plain.0 - 164.4).abs() < 6.0 && centred.0 == centred.1, "{plain:?} {centred:?}");
}

#[test]
fn text_after_a_clearing_break_goes_on_below_the_picture() {
    let text = |clear: &str| {
        let anchored = drawing("A kestrel", PICTURE, &picture("", 0, 72, "")).replace("<wp:inline", BESIDE.0).replacen("<wp:extent", BESIDE.1, 1).replace("</wp:inline>", "</wp:anchor>");
        let words = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
        let p = anchored.replacen("</w:p>", &format!("{}<w:r><w:br w:type=\"textWrapping\"{clear}/></w:r>{}</w:p>", words("Wren"), words("Finch")), 1);
        let d = open(&docx(&p, "Birds"));
        (place_of(&d, 0, "Wren"), place_of(&d, 0, "Finch"))
    };
    // the picture is 96 points high, on the left; the line after the break is beside it or below it
    let beside = text("");
    assert!(beside.0.0 == beside.1.0 && (beside.0.1 - beside.1.1).abs() < 20.0, "{beside:?}");
    assert_eq!(text(r#" w:clear="right""#), beside);
    for clear in [r#" w:clear="all""#, r#" w:clear="left""#] {
        let below = text(clear);
        assert_eq!(below.0, beside.0);
        assert!(below.1.0 < beside.1.0 - 60.0 && (below.0.1 - below.1.1 - 96.0).abs() < 3.0, "{clear}: {below:?} {beside:?}");
    }
}

/// A picture in the text's left corner, with the text going round it: what its element starts with, and
/// what stands before its size and after it.
const BESIDE: (&str, &str) = (
    r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1""#,
    concat!(
        r#"<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
        r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:wrapSquare wrapText="bothSides"/><wp:extent"#
    ),
);

#[test]
fn a_side_heading_stands_beside_the_text_that_leaves_it_room() {
    let page = |indent: u32, from: &str| {
        let frame = para_with(&run("Kestrel"), &format!(r#"<w:framePr w:w="2640" w:hSpace="240" w:wrap="around" w:vAnchor="margin" w:hAnchor="{from}"/>"#));
        let text = para_with(&run("Wren"), &format!(r#"<w:ind w:left="{indent}"/>"#));
        let d = open(&docx(&[frame, text].concat(), "Birds"));
        (place_of(&d, 0, "Kestrel"), place_of(&d, 0, "Wren"))
    };
    // the text's indent has the room, or the indent with the page's margin
    for (indent, from) in [(2880, "page"), (1500, "page"), (2880, "text")] {
        let (heading, text) = page(indent, from);
        assert!((heading.1 - text.1).abs() < 0.1 && (text.0 - heading.0 - 144.0).abs() < 0.1, "{indent} {from}: {heading:?} {text:?}");
    }
    // without room for it, it stays over the text, as a frame with no place down the page does
    let (heading, text) = page(720, "text");
    assert!(heading.1 - text.1 > 10.0, "{heading:?} {text:?}");
}

#[test]
fn a_dropped_capital_is_as_large_as_the_file_makes_it() {
    let text = "nce upon a time there was a kestrel that lived over the meadow and hunted voles. ".repeat(4);
    let page = |letters: &str| {
        let frame = r#"<w:keepNext/><w:framePr w:dropCap="drop" w:lines="3" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>"#;
        let cap = para_with(&run_with(letters, r#"<w:position w:val="-10"/><w:sz w:val="107"/>"#), frame);
        open(&docx(&[cap, para(&run(&text))].concat(), "Birds"))
    };
    let one = page("O");
    let shown = |d: &PdfDoc| d.content[0].items.iter().map(|i| (i.text.clone(), i.font_size, i.bbox)).collect::<Vec<_>>();
    let cap = one.content[0].items.iter().find(|i| i.font_size > 50.0).unwrap_or_else(|| panic!("the letter: {:?}", shown(&one)));
    assert_eq!(cap.text.trim(), "O");
    assert!((cap.font_size - 53.5).abs() < 0.1, "{}", cap.font_size);
    // it stands on the third line, in front of the first, and is read with its word
    let beside: Vec<_> = one.content[0].items.iter().filter(|i| i.font_size < 50.0 && !i.text.starts_with(' ')).map(|i| i.bbox[0]).collect();
    assert!(beside[0] > cap.bbox[2] - 3.0 && beside[2] == beside[0] && beside[3] < cap.bbox[2], "{beside:?} {:?}", cap.bbox);
    let whole = |d: &PdfDoc| d.tree.nodes.values().filter(|n| n.role() == "Span").map(|n| n.actual.clone().unwrap_or_default()).collect::<Vec<_>>();
    assert_eq!(whole(&one), ["Once"], "{}", outline(&one));
    // two letters are dropped together, one after the other
    let two = page("On");
    let large: Vec<_> = two.content[0].items.iter().filter(|i| i.font_size > 50.0).collect();
    assert_eq!(large.iter().map(|i| i.text.trim()).collect::<String>(), "On");
    assert_eq!(whole(&two), ["Onnce"], "{}", outline(&two));
    let width = large.iter().map(|i| i.bbox[2]).fold(0.0, f64::max) - large.iter().map(|i| i.bbox[0]).fold(f64::MAX, f64::min);
    assert!(width > 50.0 && large.iter().all(|i| (i.bbox[1] - large[0].bbox[1]).abs() < 0.1), "{width}");
}

#[test]
fn older_word_art_fills_its_box_with_its_own_fill_and_line() {
    let art = |look: &str, turn: &str| {
        let shape = format!(
            r##"<w:p><w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"><v:shapetype id="_x0000_t136" o:spt="136"/><v:shape type="#_x0000_t136" style="width:240pt;height:60pt{turn}" fillcolor="#c00000" {look}><v:textpath style="font-family:Arial" string="WREN"/></v:shape></w:pict></w:r></w:p>"##
        );
        let d = open(&docx(&shape, "Birds"));
        assert!(outline(&d).contains("WREN"), "{}", outline(&d));
        d
    };
    let plain = art(r#"stroked="f""#, "");
    let letters = rules_on(&plain, 0);
    let bounds = letters.iter().fold([f32::MAX, f32::MAX, 0.0, 0.0], |b, r| [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])]);
    assert!((bounds[2] - bounds[0] - 240.0).abs() < 2.0 && (bounds[3] - bounds[1] - 60.0).abs() < 2.0, "{bounds:?}");
    // turned a quarter, it is as high as it was wide
    let turned = rules_on(&art(r#"stroked="f""#, ";rotation:90"), 0);
    let high = turned.iter().map(|r| r[3]).fold(0.0, f32::max) - turned.iter().map(|r| r[1]).fold(f32::MAX, f32::min);
    assert!((high - 240.0).abs() < 2.0, "{high}");
    let outlined = art(r#"strokeweight="2pt""#, "");
    assert!(rules_on(&outlined, 0).len() > letters.len(), "the line round the letters");
}

#[test]
fn a_shaded_row_does_not_cover_the_line_under_the_cell_above_it() {
    let cell = |span: u32, pr: &str, text: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/><w:gridSpan w:val="{span}"/>{pr}</w:tcPr>{}</w:tc>"#, 2000 * span, para(&run(text)));
    let shade = r#"<w:shd w:val="clear" w:color="auto" w:fill="E5E5E5"/>"#;
    let boxed = r#"<w:tcBorders><w:bottom w:val="single" w:sz="6" w:color="000000"/></w:tcBorders>"#;
    let rows = [cell(1, "", "Kestrel") + &cell(1, &format!("{boxed}{shade}"), "Wren"), cell(2, shade, "Finch")];
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{}</w:tr><w:tr>{}</w:tr></w:tbl>"#,
        rows[0], rows[1]
    );
    let d = open(&docx(&(table + &para("")), "Birds"));
    let paths: Vec<_> = d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Path).collect();
    let last = |found: &dyn Fn(&crate::content::Item) -> bool| paths.iter().rposition(|i| found(i));
    let shading = last(&|i| i.fill[0] > 0.8 && i.bbox[2] - i.bbox[0] > 150.0).expect("the second row's shading");
    let line = last(&|i| i.fill[0] < 0.1 && i.bbox[3] - i.bbox[1] < 2.0 && i.bbox[2] - i.bbox[0] > 90.0).expect("the line under the cell");
    assert!(line > shading, "the line is drawn at {line}, the shading at {shading}");
}

#[test]
fn text_makes_room_for_a_table_placed_over_it() {
    let table = |y: i32| {
        format!(
            r#"<w:tbl><w:tblPr><w:tblpPr w:leftFromText="0" w:rightFromText="0" w:vertAnchor="text" w:horzAnchor="margin" w:tblpY="{y}"/><w:tblW w:w="9000" w:type="dxa"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="9000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="9000" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr></w:tbl>"#,
            para(&run("Finch"))
        )
    };
    let places = |y: i32| {
        let d = open(&docx(&[para(&run("Kestrel")), para(&run("Wren")), table(y), para(&run("Sparrow"))].concat(), "Birds"));
        ["Kestrel", "Wren", "Finch", "Sparrow"].map(|w| place_of(&d, 0, w).1)
    };
    // in the text's own order, and with the table ten points up over the second paragraph
    let [first, second, table_at, after] = places(1);
    assert!(first > second && second > table_at && table_at > after, "{first} {second} {table_at} {after}");
    let [first, second, table_at, after] = places(-200);
    assert!(first > table_at + 10.0 && table_at > second + 10.0 && second > after + 10.0, "{first} {table_at} {second} {after}");
}

#[test]
fn numbers_in_a_cell_stand_at_its_decimal_tab_with_no_tab_in_them() {
    let ends = |lang: &str, numbers: [&str; 3]| {
        let cell = |t: &str| {
            let text = run_with(t, &format!(r#"<w:lang w:val="{lang}"/>"#));
            let p = para_with(&text, r#"<w:tabs><w:tab w:val="decimal" w:pos="1440"/></w:tabs>"#);
            format!(r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>{p}</w:tc></w:tr>"#)
        };
        let table = format!(r#"<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{}</w:tbl>"#, numbers.map(cell).concat());
        let d = open(&docx(&[table, para(&run("Sparrow"))].concat(), "Birds"));
        numbers.map(|n| d.content[0].items.iter().find(|i| i.text.trim() == n).map(|i| i.bbox[2] as f32).unwrap())
    };
    // each has two places after its point, so all end at the same place; a whole number ends at the point
    let [a, b, whole] = ends("en-US", ["1,234.56", "7.89", "12"]);
    assert!((a - b).abs() < 0.1 && a - whole > 10.0 && a - whole < 20.0, "{a} {b} {whole}");
    let [a, b, whole] = ends("de-DE", ["1.234,56", "7,89", "12"]);
    assert!((a - b).abs() < 0.1 && a - whole > 10.0 && a - whole < 20.0, "{a} {b} {whole}");
}

#[test]
fn the_page_added_before_an_odd_page_section_is_blank() {
    let sides = ["top", "left", "bottom", "right"].map(|s| format!(r#"<w:{s} w:val="single" w:sz="12" w:space="24" w:color="000000"/>"#)).concat();
    let ends = |text: &str, kind: &str| {
        let section = format!(
            r#"<w:sectPr>{kind}<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:pgBorders w:offsetFrom="page">{sides}</w:pgBorders></w:sectPr>"#
        );
        para_with(&run(text), &section)
    };
    let d = open(&docx(&[ends("Wren", ""), ends("Finch", r#"<w:type w:val="oddPage"/>"#), para(&run("Robin"))].concat(), "Birds"));
    assert_eq!(d.pages.len(), 4);
    let drawn: Vec<usize> = d.content.iter().map(|p| p.items.len()).collect();
    assert!(drawn[0] > 1 && drawn[1] == 0 && drawn[2] > 1, "{drawn:?}");
}

#[test]
fn full_width_marks_side_by_side_are_set_closer_where_the_file_says_so() {
    let fonts = r#"<w:rFonts w:ascii="Noto Sans CJK JP" w:hAnsi="Noto Sans CJK JP" w:eastAsia="Noto Sans CJK JP"/><w:sz w:val="24"/>"#;
    if !wordcraft_pdf::has_font("Noto Sans CJK JP") {
        return;
    }
    let ends = |text: &str, setting: &str, of: &str| {
        let d = open(&docx_set(&para_with(&run_with(text, fonts), of), "Birds", styles(), setting));
        d.content[0].items.iter().map(|i| i.bbox[2]).fold(0.0, f64::max)
    };
    let closer = r#"<w:characterSpacingControl w:val="compressPunctuation"/>"#;
    // twelve points a character: a pair gives up half of one, a mark by itself nothing
    for (text, less) in [("「鳥」「巣」です", 6.0), ("鳥。」と『「巣", 12.0), ("鳥、巣です", 0.0)] {
        let saved = ends(text, r#"<w:characterSpacingControl w:val="doNotCompress"/>"#, "") - ends(text, closer, "");
        assert!((saved - less).abs() < 0.2, "{text} {saved}");
    }
    // a line that starts with a bracket starts with half of it
    let saved = ends("「鳥の巣", "", "") - ends("「鳥の巣", "", "<w:topLinePunct/>");
    assert!((saved - 6.0).abs() < 0.2, "{saved}");
}

#[test]
fn raised_text_makes_no_room_where_the_file_says_so() {
    let next = |setting: &str| {
        let raised = run_with("up", r#"<w:position w:val="24"/>"#);
        let d = open(&docx_set(&[para(&[run("Wren"), raised].concat()), para(&run("Finch"))].concat(), "Birds", styles(), &format!("<w:compat>{setting}</w:compat>")));
        place_of(&d, 0, "Finch").1
    };
    let (room, none) = (next(""), next("<w:noSpaceRaiseLower/>"));
    assert!((room - none).abs() > 5.0, "{room} {none}");
}

#[test]
fn long_words_are_broken_by_their_languages_rules_where_the_file_says_so() {
    let auto = "<w:autoHyphenation/>";
    // the words in a column narrower than any of them: how the tags hold them, and how they read
    let read = |text: &str, lang: &str, setting: &str| {
        let words = run_with(text, &format!(r#"<w:lang w:val="{lang}"/>"#));
        let word = docx_set(&para_with(&words, r#"<w:ind w:right="8400"/>"#), "Birds", styles(), setting);
        let d = open(&word);
        assert!(fails(&d).is_empty(), "{:?}", fails(&d));
        let listed = crate::contentlist::page_entries(&d, 0, &crate::contentlist::owners(&d), false).first().map(|e| e.text.clone()).unwrap_or_default();
        (outline(&d), d.full_text(d.tree.roots[0]), listed)
    };
    for (lang, text, broken) in [
        ("en-US", "tip-top responsibility characteristic", ["responsi", "charac"]),
        ("de-DE", "Verantwortung Wissenschaften", ["Verant", "Wissen"]),
        ("it-IT", "responsabilità caratteristica", ["respon", "caratteri"]),
        ("pl-PL", "odpowiedzialność charakterystyczny", ["odpowie", "charakte"]),
        ("pt-BR", "responsabilidade característica", ["respon", "de carac"]),
        ("es-ES", "responsabilidad característica", ["respon", "caracte"]),
        ("fr-FR", "responsabilité caractéristique", ["respon", "caracté"]),
        ("nl-NL", "verantwoordelijkheid", ["verant", "woorde"]),
        ("cs-CZ", "odpovědnost", ["odpověd"; 2]),
    ] {
        let (tags, whole, listed) = read(text, lang, auto);
        // each hyphen comes after the part it ends, as a soft one, and each word reads whole
        for part in broken {
            assert!(tags.contains(&format!(r#""{part}" "\u{{ad}}""#)), "{part} {tags}");
        }
        assert_eq!(whole.trim(), text);
        assert_eq!(listed, text);
        assert!(!read(text, lang, "").0.contains(r"\u{ad}"));
    }
    // no rules for Swahili here: its words are not broken as English ones
    assert!(!read("mawasiliano uwajibikaji", "sw-KE", auto).0.contains(r"\u{ad}"));
    // a broken word stays in one link and one part of another language
    let link = r#"<w:hyperlink r:id="rId4"><w:r><w:t>responsibility</w:t></w:r></w:hyperlink>"#;
    let german = run_with("Verantwortung", r#"<w:lang w:val="de-DE"/>"#);
    let body = para_with(&[run("tip-top "), link.into(), run(" and "), german].concat(), r#"<w:ind w:right="8400"/>"#);
    let tags = outline(&open(&docx_set(&body, "Birds", styles(), auto)));
    assert!(tags.matches("Link:").count() == 1 && tags.contains(r#""responsi" "\u{ad}" "bility""#) && tags.contains(r#"Span [de-DE]: "Verant" "\u{ad}" "wortung""#), "{tags}");
}

/// A section of one page with `inner` in its page borders, all four of `val`.
fn bordered(val: &str, sz: u32, words: &str) -> String {
    let side = |s: &str| format!(r#"<w:{s} w:val="{val}" w:sz="{sz}" w:space="24" w:color="auto"/>"#);
    let borders = ["top", "left", "bottom", "right"].map(side).concat();
    para_with(
        &run(words),
        &format!(
            r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:pgBorders w:offsetFrom="page">{borders}</w:pgBorders></w:sectPr>"#
        ),
    )
}

#[test]
fn a_page_border_of_little_pictures_is_drawn_round_the_page_and_is_no_content() {
    let d = open(&docx(&[bordered("apples", 24, "Orchard"), bordered("waveline", 24, "Sea"), para(&run("Plain"))].concat(), "Borders"));
    assert!(fails(&d).is_empty(), "{:?}", fails(&d));
    assert!(!outline(&d).contains("Figure"), "{}", outline(&d));
    for page in [0, 1] {
        let parts = rules_on(&d, page);
        // pictures 24 points high, 24 points in from each edge of the paper, and none on the text
        assert!(parts.len() > 60, "{}", parts.len());
        let edge = |at: usize, low: f32, high: f32| parts.iter().any(|r| r[at] >= low && r[at] <= high);
        assert!(edge(0, 23.0, 32.0) && edge(1, 23.0, 32.0) && edge(2, 580.0, 589.0) && edge(3, 760.0, 769.0), "{parts:?}");
        assert!(parts.iter().all(|r| r[2] < 49.0 || r[0] > 563.0 || r[3] < 49.0 || r[1] > 743.0));
    }
    assert!(rules_on(&d, 2).is_empty());
}

#[test]
fn the_layout_settings_of_older_files_are_kept() {
    let compat = |name: &str| format!("<w:compat><w:{name}/></w:compat>");
    let lines = |rule: &str, high: u32| -> String {
        (1..=30).map(|n| para_with(&run(&format!("Line{n}.")), &format!(r#"<w:spacing w:before="0" w:after="0" w:line="{high}" w:lineRule="{rule}"/>"#))).collect()
    };
    let at = |body: &str, setting: &str, words: &str| place_of(&open(&docx_set(body, "Old", styles(), setting)), 0, words);
    // the first line of a page goes up by the room its line height leaves over it
    for (rule, name) in [("exact", "suppressTopSpacing"), ("atLeast", "suppressTopSpacing"), ("atLeast", "suppressSpacingAtTopOfPage")] {
        let body = lines(rule, 600);
        let (usual, up) = (at(&body, "", "Line1."), at(&body, &compat(name), "Line1."));
        assert!(up.1 > usual.1 + 10.0, "{name} {rule}: {usual:?} {up:?}");
        let gap = |s: &str| at(&body, s, "Line1.").1 - at(&body, s, "Line2.").1;
        assert!((gap("") - 30.0).abs() < 0.1 && (gap(&compat(name)) - 30.0).abs() < 0.1);
    }
    // an exact height leaves its room below, and the last line of the page needs none of it
    let body = lines("exact", 830);
    let pages = |setting: &str| {
        let d = open(&docx_set(&body, "Old", styles(), setting));
        (0..d.content.len()).filter(|p| d.content[*p].items.iter().any(|i| i.text.contains("Line"))).map(|p| d.content[p].items.iter().filter(|i| i.text.contains("Line")).count()).collect::<Vec<_>>()
    };
    let (on_top, both) = (compat("noExtraLineSpacing"), "<w:compat><w:noExtraLineSpacing/><w:suppressBottomSpacing/></w:compat>");
    assert!(at(&body, &on_top, "Line1.").1 > at(&body, "", "Line1.").1 + 20.0);
    assert_eq!((pages(&on_top)[0], pages(both)[0]), (15, 16));
    // spaces at the end of a line go on to the next one
    let body = para(&run(&format!("Words{}after", " ".repeat(260))));
    let ends = |setting: &str| {
        let d = open(&docx_set(&body, "Old", styles(), setting));
        d.content[0].items.iter().filter(|i| i.text.contains("after")).map(|i| i.bbox[2]).fold(0.0, f64::max)
    };
    assert!(ends(&compat("wrapTrailSpaces")) > ends("") + 20.0, "{} {}", ends(&compat("wrapTrailSpaces")), ends(""));
    // letters are set apart by whole points
    let body = para(&[run_with("mmmm", r#"<w:spacing w:val="35"/>"#), run("End")].concat());
    let (part, whole) = (at(&body, "", "End").0, at(&body, &compat("spacingInWholePoints"), "End").0);
    assert!((part - whole - 3.0).abs() < 0.2, "{part} {whole}");
    // the borders at a paragraph's sides change places on odd pages
    let settings = format!("<w:mirrorMargins/><w:evenAndOddHeaders/>{}", compat("swapBordersFacingPages"));
    let side = r#"<w:pageBreakBefore/><w:pBdr><w:left w:val="single" w:sz="24" w:space="4" w:color="FF0000"/></w:pBdr>"#;
    let d = open(&docx_set(&[para_with(&run("One"), side), para_with(&run("Two"), side)].concat(), "Old", styles(), &settings));
    assert!(rules_on(&d, 0).iter().any(|r| r[0] > 500.0) && rules_on(&d, 1).iter().any(|r| r[2] < 100.0), "{:?} {:?}", rules_on(&d, 0), rules_on(&d, 1));
}

#[test]
fn frames_that_keep_clear_of_others_and_kana_set_closer() {
    let frame = |y: u32, words: &str, more: &str| {
        para_with(&run(words), &format!(r#"<w:framePr w:w="2000" w:wrap="around" w:vAnchor="page" w:hAnchor="page" w:x="2000" w:y="{y}"/>{more}"#))
    };
    let body = |more: &str| [frame(3000, "First", ""), frame(3100, "Second", more), para(&run("Text"))].concat();
    let gap = |more: &str| {
        let d = open(&docx(&body(more), "Frames"));
        assert!(fails(&d).is_empty());
        place_of(&d, 0, "First").1 - place_of(&d, 0, "Second").1
    };
    assert!((gap("") - 5.0).abs() < 0.5 && gap("<w:suppressOverlap/>") > 10.0, "{} {}", gap(""), gap("<w:suppressOverlap/>"));
    // justified kana closer together leave less for the last line
    let kana = para_with(&run(&"ひらがなとカタカナのことばをならべてみます。".repeat(12)), r#"<w:jc w:val="both"/>"#);
    let last = |setting: &str| {
        let d = open(&docx_set(&kana, "Kana", styles(), setting));
        let low = d.content[0].items.iter().map(|i| i.bbox[1]).fold(f64::MAX, f64::min);
        let of: Vec<_> = d.content[0].items.iter().filter(|i| i.bbox[1] < low + 3.0).map(|i| i.bbox[2]).collect();
        (low, of.into_iter().fold(0.0, f64::max))
    };
    let (usual, closer) = (last(""), last(r#"<w:characterSpacingControl w:val="compressPunctuationAndJapaneseKana"/>"#));
    assert!(closer.0 > usual.0 + 5.0 || closer.1 < usual.1 - 5.0, "{usual:?} {closer:?}");
}

#[test]
fn a_shape_mirrored_below_itself_is_one_figure_that_fades() {
    let plain = shape(r#"<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom>"#);
    let mirrored = plain.replace(
        "</wps:spPr>",
        r#"<a:effectLst><a:reflection stA="60000" endA="0" endPos="60000" dist="38100" dir="5400000" sy="-100000" algn="bl" rotWithShape="0"/></a:effectLst></wps:spPr>"#,
    );
    let (one, two) = (open(&docx(&plain, "Shapes")), open(&docx(&mirrored, "Shapes")));
    assert!(fails(&two).is_empty(), "{:?}", fails(&two));
    assert_eq!((figures(&two), outline(&two).matches("Figure").count()), (figures(&one), outline(&one).matches("Figure").count()));
    let low = |d: &PdfDoc| rules_on(d, 0).iter().map(|r| r[1]).fold(f32::MAX, f32::min);
    // three points below the shape, its whole outline, 96 high, of which a clip leaves what is seen
    assert!((low(&one) - low(&two) - 99.0).abs() < 2.0, "{} {}", low(&one), low(&two));
}

const DIAGRAM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

/// A Word file with a SmartArt diagram, `alt` its description, of the given parts.
fn smart_art(alt: &str, parts: &[(&'static str, &str, String)]) -> PdfDoc {
    let ids = format!(r#"<dgm:relIds xmlns:dgm="{DIAGRAM}" r:dm="part0"/>"#);
    open(&docx_with(&[drawing(alt, DIAGRAM, &ids), para(&run("After it"))].concat(), "Steps", styles(), "", parts))
}

/// A SmartArt diagram's data, with `more` in its list of points and `joins` between them.
fn diagram_data(more: &str, joins: &str) -> String {
    format!(
        r#"<dgm:dataModel xmlns:dgm="{DIAGRAM}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst><dgm:pt modelId="0" type="doc"><dgm:prSet loTypeId="urn:microsoft.com/office/officeart/2005/8/layout/hierarchy1"/></dgm:pt>{more}</dgm:ptLst><dgm:cxnLst>{joins}</dgm:cxnLst><dgm:bg/><dgm:whole/><a:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="part1" minVer="http://schemas.openxmlformats.org/drawingml/2006/diagram"/></a:ext></a:extLst></dgm:dataModel>"#
    )
}

#[test]
fn a_smart_art_diagrams_words_are_text_and_its_bullets_and_numbers_are_lists() {
    let words = |mark: &str, level: u8, text: &str| format!(r#"<a:p><a:pPr lvl="{level}" marL="63500" indent="-63500">{mark}</a:pPr><a:r><a:rPr sz="900"/><a:t>{text}</a:t></a:r></a:p>"#);
    let shape = |x: u32, text: &str| {
        format!(
            r#"<dsp:sp><dsp:spPr><a:xfrm><a:off x="{x}" y="0"/><a:ext cx="908000" cy="1219200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="DDEEFF"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr/>{text}</dsp:txBody></dsp:sp>"#
        )
    };
    let (number, dot) = (r#"<a:buAutoNum type="arabicPeriod"/>"#, r#"<a:buChar char="&#8226;"/>"#);
    let steps = [words(number, 1, "Dig"), words(dot, 2, "Deep"), words(number, 1, "Plant")].concat();
    let saved = format!(
        r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dsp:spTree>{}{}</dsp:spTree></dsp:drawing>"#,
        shape(0, &words("", 0, "Garden")),
        shape(920_000, &steps)
    );
    let d = smart_art("", &[("word/diagrams/data1.xml", "diagramData", diagram_data("", "")), ("word/diagrams/drawing1.xml", "diagramDrawing", saved)]);
    let tags = outline(&d);
    let at = |w: &str| tags.find(w).unwrap_or_else(|| panic!("{w} in {tags}"));
    assert!(at("Garden") < at("Dig") && at("Dig") < at("Deep") && at("Deep") < at("Plant") && at("Plant") < at("After it"), "{tags}");
    assert!(tags.contains("1.") && tags.contains("2."), "its numbers count on: {tags}");
    assert_eq!(tags.lines().filter(|l| l.trim_start().starts_with("L:") || l.trim_start().starts_with("L ")).count(), 2, "a list in a list: {tags}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_smart_art_diagram_with_no_drawing_saved_still_shows_all_its_words() {
    let point = |id: u8, text: &str| format!(r#"<dgm:pt modelId="{id}"><dgm:t><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></dgm:t></dgm:pt>"#);
    let join = |from: u8, to: u8, at: u8| format!(r#"<dgm:cxn srcId="{from}" destId="{to}" srcOrd="{at}" destOrd="0"/>"#);
    let points = [point(1, "Head"), point(3, "Right"), point(2, "Left")].concat();
    let d = smart_art("", &[("word/diagrams/data1.xml", "diagramData", diagram_data(&points, &[join(0, 1, 0), join(1, 2, 0), join(1, 3, 1)].concat()))]);
    let (head, left, right) = (place_of(&d, 0, "Head"), place_of(&d, 0, "Left"), place_of(&d, 0, "Right"));
    assert!(head.1 > left.1 && left.0 < right.0, "{head:?} {left:?} {right:?}");
    let tags = outline(&d);
    assert!(tags.find("Head") < tags.find("Left") && tags.find("Left") < tags.find("Right"), "{tags}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_smart_art_diagram_with_no_drawing_saved_is_laid_out_as_its_layout_says() {
    let point = |id: u8, text: &str| format!(r#"<dgm:pt modelId="{id}"><dgm:t><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></dgm:t></dgm:pt>"#);
    let join = |to: u8| format!(r#"<dgm:cxn srcId="0" destId="{to}" srcOrd="{to}" destOrd="0"/>"#);
    let points = [point(1, "Dig"), point(2, "Plant"), point(3, "Water")].concat();
    // three boxes one under the other, half a box's height apart
    let layout = format!(
        r#"<dgm:layoutDef xmlns:dgm="{DIAGRAM}"><dgm:layoutNode name="all"><dgm:alg type="lin"><dgm:param type="linDir" val="fromT"/></dgm:alg><dgm:shape/>
        <dgm:constrLst><dgm:constr type="w" for="ch" forName="box" refType="w" fact="0.5"/><dgm:constr type="h" for="ch" forName="box" refType="h"/><dgm:constr type="h" for="ch" forName="gap" refType="h" refFor="ch" refForName="box" fact="0.5"/></dgm:constrLst>
        <dgm:forEach axis="ch" ptType="node"><dgm:layoutNode name="box" styleLbl="node1"><dgm:alg type="tx"/><dgm:shape type="rect"/><dgm:presOf axis="self" ptType="node"/><dgm:ruleLst><dgm:rule type="primFontSz" val="5" fact="NaN" max="NaN"/></dgm:ruleLst></dgm:layoutNode>
        <dgm:forEach axis="followSib" ptType="sibTrans" cnt="1"><dgm:layoutNode name="gap"><dgm:alg type="sp"/><dgm:shape/></dgm:layoutNode></dgm:forEach></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"#
    );
    let ids = format!(r#"<dgm:relIds xmlns:dgm="{DIAGRAM}" r:dm="part0" r:lo="part1"/>"#);
    let parts = || [("word/diagrams/data1.xml", "diagramData", diagram_data(&points, &[join(1), join(2), join(3)].concat())), ("word/diagrams/layout1.xml", "diagramLayout", layout.clone())];
    // a file saved as Strict Open XML has other names for the same things
    for space in [DIAGRAM, "http://purl.oclc.org/ooxml/drawingml/diagram"] {
        let parts = parts().map(|(path, kind, xml)| (path, kind, xml.replace(DIAGRAM, space)));
        let d = open(&docx_with(&[drawing("", space, &ids.replace(DIAGRAM, space)), para(&run("After it"))].concat(), "Steps", styles(), "", &parts));
        let at: Vec<(f32, f32)> = ["Dig", "Plant", "Water"].iter().map(|w| place_of(&d, 0, w)).collect();
        assert!((at[0].1 - at[1].1 - (at[1].1 - at[2].1)).abs() < 0.5 && at[0].1 - at[1].1 > 10.0, "as far from each other: {at:?}");
        let tags = outline(&d);
        assert!(tags.find("Dig") < tags.find("Plant") && tags.find("Plant") < tags.find("Water") && tags.find("Water") < tags.find("After it"), "{tags}");
        assert_eq!(fails(&d), Vec::<String>::new());
    }
}

#[test]
fn a_photograph_filling_a_shape_with_no_description_asks_for_one() {
    let of = |fill: &str| {
        let inner = format!(r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1219200"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom>{fill}</wps:spPr><wps:bodyPr/></wps:wsp>"#);
        fails(&open(&docx(&[drawing("", SHAPE, &inner), para(&run("Heron"))].concat(), "Birds")))
    };
    let asked = of(r#"<a:blipFill><a:blip r:embed="rId7"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#);
    assert!(!asked.is_empty() && asked.iter().all(|m| m.contains("Figure")), "{asked:?}");
    // a pattern or a texture shows nothing to describe
    assert_eq!(of(r#"<a:pattFill prst="wdUpDiag"><a:fgClr><a:srgbClr val="003399"/></a:fgClr><a:bgClr><a:srgbClr val="FFFFFF"/></a:bgClr></a:pattFill>"#), Vec::<String>::new());
    assert_eq!(of(r#"<a:blipFill><a:blip r:embed="rId7"/><a:tile/></a:blipFill>"#), Vec::<String>::new());
}

#[test]
fn a_footnotes_list_and_table_are_inside_its_note() {
    let mark = r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r>"#;
    let notes = format!(
        r#"<w:footnotes {W}><w:footnote w:id="1">{}{}{}{}{}</w:footnote></w:footnotes>"#,
        para(&format!("{mark}{}", run(" It begins"))),
        item(2, 0, "First"),
        item(2, 0, "Second"),
        table(&[["Plant", "Month"], ["Peas", "June"]]),
        para(&run("and ends."))
    );
    let body = para(&format!(r#"{}<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="1"/></w:r>"#, run("Text")));
    let d = open(&docx_with(&body, "Notes", styles(), "", &[("word/footnotes.xml", "footnotes", notes)]));
    let tags = outline(&d);
    let deep = |l: &str| l.len() - l.trim_start().len();
    let lines: Vec<&str> = tags.lines().collect();
    let note = lines.iter().position(|l| l.trim_start().starts_with("Note")).unwrap_or_else(|| panic!("{tags}"));
    let inside: Vec<&str> = lines[note + 1..].iter().take_while(|l| deep(l) > deep(lines[note])).copied().collect();
    for word in ["It begins", "First", "Second", "Peas", "and ends."] {
        assert!(inside.iter().any(|l| l.contains(word)), "{word} in {tags}");
    }
    assert_eq!(inside.iter().filter(|l| l.trim_start().starts_with("LI")).count(), 2, "{tags}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn a_shapes_corners_are_drawn_as_the_file_says() {
    let of = |corner: &str| {
        let d = open(&docx(&shape(&format!(r#"<a:prstGeom prst="triangle"><a:avLst/></a:prstGeom><a:ln w="76200"><a:solidFill><a:srgbClr val="000000"/></a:solidFill>{corner}</a:ln>"#)), "Shapes"));
        let ops = d.doc.get_and_decode_page_content(d.pages[0]).expect("the page's content").operations;
        ops.iter().filter(|o| o.operator == "j").filter_map(|o| o.operands.first()?.as_i64().ok()).next_back().unwrap_or(0)
    };
    assert_eq!([of(r#"<a:miter lim="800000"/>"#), of("<a:round/>"), of("<a:bevel/>")], [0, 1, 2]);
}

/// Which page `words` are on.
fn page_of(d: &PdfDoc, words: &str) -> Option<usize> {
    (0..d.content.len()).find(|p| d.content[*p].items.iter().any(|i| i.text.contains(words)))
}

#[test]
fn a_placed_table_is_kept_whole_where_an_older_file_asks() {
    let rows: String = (0..12).map(|n| format!(r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr>"#, para(&run(&format!("Row{n}."))))).collect();
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" w:horzAnchor="margin" w:tblpX="0" w:tblpY="1"/><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid>{rows}</w:tbl>"#
    );
    let lines: String = (0..30).map(|n| para(&run(&format!("Line{n}.")))).collect();
    let body = [lines, table, para(&run("Text after the table"))].concat();
    let of = |settings: &str| open(&docx_set(&body, "Birds", styles(), settings));
    let whole = of("<w:compat><w:doNotBreakWrappedTables/></w:compat>");
    let page = page_of(&whole, "Row0.").expect("the table");
    assert!((0..12).all(|n| page_of(&whole, &format!("Row{n}.")) == Some(page)), "{}", outline(&whole));
    assert_eq!(fails(&whole), Vec::<String>::new());
    // not a line or a row is lost either way
    for d in [&whole, &of("")] {
        assert!((0..30).all(|n| page_of(d, &format!("Line{n}.")).is_some()) && (0..12).all(|n| page_of(d, &format!("Row{n}.")).is_some()));
    }
}

#[test]
fn the_heavier_of_two_cells_lines_is_the_one_drawn_between_them() {
    let line = |side: &str, size: u32| format!(r#"<w:{side} w:val="single" w:sz="{size}" w:space="0" w:color="000000"/>"#);
    let cell = |text: &str, borders: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="2700" w:type="dxa"/><w:tcBorders>{borders}</w:tcBorders></w:tcPr>{}</w:tc>"#, para(&run(text)));
    let across = |above: u32, below: u32| {
        let table = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="2700" w:type="dxa"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="2700"/></w:tblGrid><w:tr>{}</w:tr><w:tr>{}</w:tr></w:tbl>"#,
            cell("Wren", &line("bottom", above)),
            cell("Robin", &line("top", below))
        );
        let d = open(&docx(&[table, para(&run("Sparrow"))].concat(), "Birds"));
        let ys: std::collections::BTreeSet<i32> = rules_on(&d, 0).iter().filter(|l| l[2] - l[0] > 100.0).map(|l| (l[1] * 10.0) as i32).collect();
        let ops = d.doc.get_and_decode_page_content(d.pages[0]).expect("the page's content").operations;
        let wide: Vec<f32> = ops.iter().filter(|o| o.operator == "w").filter_map(|o| o.operands.first()?.as_float().ok()).collect();
        (ys.len(), wide)
    };
    for (above, below) in [(48, 8), (8, 48)] {
        let (places, wide) = across(above, below);
        assert!(places == 1 && !wide.is_empty() && wide.iter().all(|w| *w == 6.0), "{above} over {below}: {places} {wide:?}");
    }
}

#[test]
fn a_groups_words_are_read_next_to_the_picture_they_stand_by() {
    let words = |x: u32, text: &str| {
        format!(
            r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="{}" y="609600"/><a:ext cx="762000" cy="609600"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>"#,
            x * 12700,
            para(&run(text))
        )
    };
    let inner = format!(
        r#"<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1219200"/><a:chOff x="0" y="0"/><a:chExt cx="1828800" cy="1219200"/></a:xfrm></wpg:grpSpPr>{}{}{}{}</wpg:wgp>"#,
        picture("A brown one", 0, 60, ""),
        words(0, "Kestrel"),
        picture("A small one", 72, 60, ""),
        words(72, "Wren")
    );
    let d = open(&docx(&[drawing("", GROUP, &inner), para(&run("After"))].concat(), "Birds"));
    let tags = outline(&d);
    let read: Vec<&str> = tags.lines().filter_map(|l| ["Figure", "Kestrel", "Wren", "After"].into_iter().find(|w| l.contains(w) && !l.contains('<'))).collect();
    assert_eq!(read, ["Figure", "Kestrel", "Figure", "Wren", "After"], "{tags}");
    assert_eq!(figures(&d), ["A brown one", "A small one"]);
    assert_eq!(fails(&d), Vec::<String>::new());
}

// ----- as in Word's own PDFs of its files (the VPAT 2.5 template and NCCIH's forms) -----

/// The end of a section, for a paragraph's properties: how the next one starts, its page and its columns.
/// The page `small` has room for five lines of 20 points.
fn section_end(start: &str, page: &str, columns: &str) -> String {
    let size = match page {
        "small" => r#"w:w="12240" w:h="4880""#,
        "wide" => r#"w:w="15840" w:h="12240" w:orient="landscape""#,
        _ => r#"w:w="12240" w:h="15840""#,
    };
    format!(r#"<w:sectPr><w:type w:val="{start}"/><w:pgSz {size}/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>{columns}</w:sectPr>"#)
}

/// Spacing of a paragraph whose lines are 20 points high.
const TWENTY: &str = r#"<w:spacing w:before="0" w:after="0" w:line="400" w:lineRule="exact"/>"#;

#[test]
fn a_section_on_paper_of_another_size_starts_a_page() {
    let wide = [para_with(&run("Wren"), &section_end("nextPage", "", "")), para_with(&run("Finch"), &section_end("continuous", "wide", "")), para(&run("Robin"))].concat();
    let d = open(&docx(&wide, "Birds"));
    assert_eq!((page_of(&d, "Wren"), page_of(&d, "Finch"), page_of(&d, "Robin")), (Some(0), Some(1), Some(2)));
    let same = [para_with(&run("Wren"), &section_end("nextPage", "", "")), para_with(&run("Finch"), &section_end("continuous", "", "")), para(&run("Robin"))].concat();
    assert_eq!(page_of(&open(&docx(&same, "Birds")), "Finch"), Some(0));
}

#[test]
fn an_empty_paragraph_that_ends_a_section_takes_no_page_of_its_own() {
    let mut body: String = ["One", "Two", "Three", "Four", "Five"].iter().map(|t| para_with(&run(t), TWENTY)).collect();
    body.push_str(&para_with("", &format!("{TWENTY}{}", section_end("nextPage", "small", ""))));
    body.push_str(&para(&run("Last")));
    let d = open(&docx(&body, "Pages"));
    assert_eq!((d.pages.len(), page_of(&d, "Last")), (2, Some(1)));
}

#[test]
fn an_empty_paragraph_that_ends_a_section_takes_its_space_after_off_the_space_below_it() {
    let below = |after: u32| {
        let end = format!(r#"<w:spacing w:after="{after}"/>{}"#, section_end("nextPage", "", ""));
        let body = [
            para_with(&run("Wren"), r#"<w:spacing w:after="60"/>"#),
            para_with("", &end),
            para_with(&run("Finch"), &format!(r#"<w:spacing w:before="160"/>{}"#, section_end("continuous", "", r#"<w:cols w:num="2"/>"#))),
        ];
        place_of(&open(&docx(&body.concat(), "Birds")), 0, "Finch").1
    };
    // 8 points before, less 6 instead of the 3 of the paragraph above
    assert!((below(120) - below(0) - 3.0).abs() < 0.1, "{} {}", below(120), below(0));
}

#[test]
fn a_paragraph_that_starts_with_a_break_keeps_its_space_before() {
    let from = |kind: &str, before: u32| {
        let br = format!(r#"<w:r><w:br w:type="{kind}"/></w:r>"#);
        let end = section_end("nextPage", "", r#"<w:cols w:num="2" w:space="720"/>"#);
        let body = [
            para_with(&run("Wren"), r#"<w:spacing w:before="0" w:after="200"/>"#),
            para_with(&format!("{br}{}", run("Finch")), &format!(r#"<w:spacing w:before="{before}" w:after="0"/>{end}"#)),
            para(&run("Robin")),
        ];
        let d = open(&docx(&body.concat(), "Birds"));
        place_of(&d, page_of(&d, "Finch").unwrap(), "Finch").1
    };
    // 24 points, less the 10 after the paragraph above
    for kind in ["page", "column"] {
        assert!((from(kind, 0) - from(kind, 480) - 14.0).abs() < 0.1, "{kind}: {} {}", from(kind, 0), from(kind, 480));
    }
}

#[test]
fn a_tab_stop_past_the_right_indent_is_kept_up_to_the_margin() {
    let of = |stop: u32| {
        let ppr = format!(r#"<w:tabs><w:tab w:val="left" w:pos="{stop}"/></w:tabs><w:ind w:right="1440"/>"#);
        let d = open(&docx(&para_with("<w:r><w:t>Wren</w:t></w:r><w:r><w:tab/><w:t>Finch</w:t></w:r>", &ppr), "Birds"));
        d.content[0].items.iter().find(|i| i.text.contains("Finch")).map(|i| i.bbox[2]).unwrap()
    };
    // the text is 468 points wide: a stop at 414, and one past the margin
    assert!(of(8280) > 72.0 + 414.0, "{}", of(8280));
    assert!(of(9800) < 72.0 + 414.0, "{}", of(9800));
}

/// A table of `rows`, each its properties and its cells' (properties and content), with lines round them.
fn lined_table(rows: &[(&str, Vec<(&str, String)>)], line: &str) -> String {
    let sides: String = ["top", "left", "bottom", "right", "insideH", "insideV"].iter().map(|s| format!("<w:{s} {line}/>")).collect();
    let rows: String = rows
        .iter()
        .map(|(props, cells)| {
            let cells: String = cells.iter().map(|(p, inner)| format!(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/>{p}</w:tcPr>{inner}</w:tc>"#)).collect();
            format!("<w:tr><w:trPr>{props}</w:trPr>{cells}</w:tr>")
        })
        .collect();
    format!(r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblBorders>{sides}</w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>{rows}</w:tbl>"#)
}
const THIN: &str = r#"w:val="single" w:sz="4" w:space="0" w:color="auto""#;

#[test]
fn a_row_is_kept_with_the_next_also_when_its_first_cell_goes_on_from_the_row_above() {
    let on = |keep: &str| {
        let cell = |text: &str, keep: &str| para_with(&if text.is_empty() { String::new() } else { run(text) }, &format!("{keep}{TWENTY}"));
        let table = lined_table(
            &[
                ("", vec![(r#"<w:vMerge w:val="restart"/>"#, cell("Birds", "<w:keepNext/>")), ("", cell("Wren", "<w:keepNext/>"))]),
                ("", vec![("<w:vMerge/>", cell("", keep)), ("", cell("Finch", keep))]),
                ("", vec![("<w:vMerge/>", cell("", "")), ("", cell("Robin", ""))]),
            ],
            THIN,
        );
        let lines: String = ["One", "Two"].iter().map(|t| para_with(&run(t), TWENTY)).collect();
        let body = [lines, table, para_with("", &section_end("nextPage", "small", "")), para(&run("Last"))].concat();
        let d = open(&docx(&body, "Birds"));
        [page_of(&d, "Wren"), page_of(&d, "Robin")]
    };
    assert_eq!(on(""), [Some(0), Some(1)]);
    assert_eq!(on("<w:keepNext/>"), [Some(1), Some(1)]);
}

#[test]
fn a_row_over_two_pages_ends_right_below_what_it_keeps() {
    let line = |t: &str| para_with(&run(t), TWENTY);
    let many: String = ["Wren", "Finch", "Robin", "Heron", "Kestrel", "Falcon"].iter().map(|t| line(t)).collect();
    // ten points are taken above the table: four lines of 20 fit under them, and ten points are left
    let above = para_with(&run("One"), r#"<w:spacing w:before="0" w:after="0" w:line="200" w:lineRule="exact"/>"#);
    let body = [above, lined_table(&[("", vec![("", many), ("", line("Birds"))])], THIN), para_with("", &section_end("nextPage", "small", "")), para(&run("Last"))].concat();
    let d = open(&docx(&body, "Birds"));
    assert_eq!([page_of(&d, "Heron"), page_of(&d, "Kestrel")], [Some(0), Some(1)]);
    let lowest = rules_on(&d, 0).iter().map(|r| r[1]).fold(f32::MAX, f32::min);
    assert!((80.0..83.0).contains(&lowest), "{lowest}");
}

#[test]
fn a_raised_table_line_is_a_light_and_a_dark_one() {
    let d = open(&docx(&lined_table(&[("", vec![("", para(&run("Wren"))), ("", para(&run("Finch")))])], r#"w:val="outset" w:sz="12" w:space="0" w:color="auto""#), "Birds"));
    let ops = d.doc.get_and_decode_page_content(d.pages[0]).unwrap().operations;
    let greys: Vec<i64> = ops
        .iter()
        .filter(|o| ["rg", "RG", "g", "G"].contains(&o.operator.as_str()))
        .filter_map(|o| o.operands.first()?.as_float().ok())
        .map(|v| (v * 255.0).round() as i64)
        .collect();
    assert!(greys.contains(&0xF0) && greys.contains(&0xA0), "{greys:?}");
}

#[test]
fn a_table_stands_where_its_style_sets_it() {
    let at = |indent: &str| {
        let own = format!(r#"<w:style w:type="table" w:styleId="Moved"><w:name w:val="Moved"/><w:tblPr>{indent}</w:tblPr></w:style></w:styles>"#);
        let table = lined_table(&[("", vec![("", para(&run("Wren"))), ("", para(&run("Finch")))])], THIN).replace("<w:tblPr>", r#"<w:tblPr><w:tblStyle w:val="Moved"/>"#);
        place_of(&open(&docx_styled(&table, "Birds", styles().replace("</w:styles>", &own))), 0, "Wren").0
    };
    let moved = at(r#"<w:tblInd w:w="720" w:type="dxa"/>"#) - at("");
    assert!((moved - 36.0).abs() < 0.1, "{moved}");
}

/// How many columns each `TD` is counted as, and how many rows.
fn spans(d: &PdfDoc) -> Vec<(i64, i64)> {
    let of = |id, name| match d.attr(id, "Table", name) {
        Some(lopdf::Object::Integer(n)) => n,
        _ => 1,
    };
    d.tree.order.iter().filter(|id| d.tree.nodes[id].role() == "TD").map(|id| (of(*id, b"ColSpan"), of(*id, b"RowSpan"))).collect()
}

#[test]
fn a_tables_rows_are_as_wide_as_each_other_whatever_the_file_leaves_out() {
    let cell = |own: &str, text: &str| format!("<w:tc><w:tcPr>{own}</w:tcPr>{}</w:tc>", para(&run(text)));
    let table = |rows: &[String]| {
        let rows: String = rows.iter().map(|r| format!("<w:tr>{r}</w:tr>")).collect();
        open(&docx(&format!(r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>{rows}</w:tbl>"#), "Birds"))
    };
    let three = ["Wren", "Finch", "Heron"].map(|t| cell("", t)).concat();
    // A row that ends early and does not say so.
    let d = table(&[three.clone(), cell("", "Owl")]);
    assert_eq!(spans(&d), [(1, 1), (1, 1), (1, 1), (3, 1)]);
    assert_eq!(fails(&d), Vec::<String>::new());
    // Rows with nothing but one cell from above: they are no rows to a reader.
    let (all, down, on) = (r#"<w:gridSpan w:val="3"/>"#, r#"<w:vMerge w:val="restart"/>"#, "<w:vMerge/>");
    let d = table(&[three.clone(), cell(&format!("{all}{down}"), "Owl"), cell(&format!("{all}{on}"), ""), three.clone()]);
    assert_eq!(fails(&d), Vec::<String>::new());
    let rows = d.tree.nodes.values().filter(|n| n.role() == "TR").count();
    assert!(rows == 4 || (rows == 3 && spans(&d)[3] == (3, 1)), "{rows} rows, {:?}", spans(&d));
    // Rows set in from the left, their first cell merged down.
    let set_in = |r: String| format!(r#"<w:trPr><w:gridBefore w:val="1"/></w:trPr>{r}"#);
    let d = table(&[set_in([cell(down, "Owl"), cell("", "Tern")].concat()), set_in([cell(on, ""), cell("", "Lark")].concat()), three.clone()]);
    assert_eq!(fails(&d), Vec::<String>::new());
    assert_eq!(spans(&d)[..3], [(2, 2), (1, 1), (1, 1)]);
    // A row whose last cell goes on from above and that ends early.
    let d = table(&[three, [cell("", "Owl"), cell(down, "Tern")].concat(), [cell("", "Lark"), cell(on, "")].concat()]);
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn every_kind_of_file_word_opens_is_told_by_what_it_holds() {
    use crate::wordkinds::{Kind, kind};
    let xml = |ns: &str| format!(r#"<?xml version="1.0"?><w:wordDocument xmlns:w="{ns}"><w:body><w:p><w:r><w:t>Kestrel</w:t></w:r></w:p></w:body></w:wordDocument>"#);
    let old_xml = xml("http://schemas.microsoft.com/office/word/2003/wordml");
    let web = "<html><head><title>Birds</title></head><body><h1>Birds of prey</h1><p>Kestrel</p></body></html>";
    let archive = format!("MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/html; charset=\"utf-8\"\r\nContent-Location: file:///a.htm\r\n\r\n{web}\r\n--b--\r\n");
    for (bytes, is) in [
        (r"{\rtf1\ansi Kestrel\par}", Kind::RichText),
        (&old_xml, Kind::Xml),
        (web, Kind::WebPage),
        (&format!("\u{FEFF}<?xml version=\"1.0\"?>\n<!-- a -->\n<!DOCTYPE html>{web}"), Kind::WebPage),
        (&archive, Kind::WebArchive),
    ] {
        assert_eq!(kind(bytes.as_bytes()), is, "{bytes}");
        let d = open(bytes.as_bytes());
        assert!(outline(&d).contains("Kestrel"), "{bytes}: {}", outline(&d));
    }
    assert!(outline(&open(web.as_bytes())).contains("H1"));
    assert_eq!((kind(&garden()), kind(CURVES_DOC)), (Kind::Package, Kind::Binary));
    // XML that is no Word document, and text that is nothing of the kind.
    for bytes in ["<?xml version=\"1.0\"?><feed><entry/></feed>", "Just words.", ""] {
        assert!(matches!(to_pdf(bytes.as_bytes(), None), Err(WordError::Other(_))), "{bytes}");
    }
}

#[test]
fn parts_of_other_kinds_are_put_in_where_the_document_has_them() {
    let with = |name: &'static str, held: &str| {
        let body = [para(&run("Before")), r#"<w:altChunk r:id="part0"/>"#.to_string(), para(&run("After"))].concat();
        outline(&open(&docx_with(&body, "Birds", styles(), "", &[(name, "aFChunk", held.to_string())])))
    };
    let inner = String::from_utf8(docx(&para(&run("Kestrel")), "")).ok();
    let mut held = vec![
        ("word/chunk.rtf", r"{\rtf1\ansi Kestrel\par}".to_string()),
        ("word/chunk.htm", "<html><body><p>Kestrel</p></body></html>".to_string()),
        ("word/chunk.txt", "Kestrel".to_string()),
        ("word/chunk.mht", "MIME-Version: 1.0\r\nContent-Type: text/html; charset=\"utf-8\"\r\n\r\n<html><body><p>Kestrel</p></body></html>".to_string()),
        ("word/chunk.xml", r#"<?xml version="1.0"?><w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml"><w:body><w:p><w:r><w:t>Kestrel</w:t></w:r></w:p></w:body></w:wordDocument>"#.to_string()),
    ];
    held.extend(inner.map(|d| ("word/chunk.docx", d)));
    for (name, held) in held {
        let tags = with(name, &held);
        let at = |word: &str| tags.find(word).unwrap_or_else(|| panic!("no {word} from {name}: {tags}"));
        assert!(at("Before") < at("Kestrel") && at("Kestrel") < at("After"), "{name}: {tags}");
    }
}

#[test]
fn controls_of_the_control_toolbox_are_form_fields() {
    let page = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let html = [
        "<INPUT TYPE=\"radio\" NAME=\"meal\" CHECKED>",
        "<INPUT TYPE=\"radio\" NAME=\"meal\">",
        "<INPUT TYPE=\"text\" NAME=\"town\" VALUE=\"Leeds\" MAXLENGTH=\"30\">",
        "<SELECT NAME=\"day\"><OPTION VALUE=\"1\">Monday<OPTION SELECTED VALUE=\"2\">Tuesday</SELECT>",
    ];
    let names: [[&'static str; 3]; 4] = [
        ["word/a1.xml", "word/_rels/a1.xml.rels", "word/a1.bin"],
        ["word/a2.xml", "word/_rels/a2.xml.rels", "word/a2.bin"],
        ["word/a3.xml", "word/_rels/a3.xml.rels", "word/a3.bin"],
        ["word/a4.xml", "word/_rels/a4.xml.rels", "word/a4.bin"],
    ];
    let mut parts: Vec<(&'static str, &str, String)> = vec![];
    let mut body = String::new();
    for (i, (html, [ocx, rels, bin])) in html.iter().zip(names).enumerate() {
        let class = "{5512D11A-5CC6-11CF-8D67-00AA00BDCE1D}";
        parts.push((ocx, "control", format!(r#"<ax:ocx xmlns:ax="http://schemas.microsoft.com/office/2006/activeX" xmlns:r="{page}" ax:classid="{class}" ax:persistence="persistStream" r:id="rId1"/>"#)));
        parts.push((rels, "other", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2006/relationships/activeXControlBinary" Target="{}"/></Relationships>"#, bin.trim_start_matches("word/"))));
        parts.push((bin, "other", html.chars().flat_map(|c| [c, '\0']).collect()));
        let control = format!(r#"<w:r><w:object><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="c{i}" style="width:90pt;height:18pt"/><w:control r:id="part{}" w:name="C{i}" w:shapeid="c{i}"/></w:object></w:r>"#, 3 * i);
        let words = ["Fish", "Bread", "Town: ", "Day: "][i];
        body.push_str(&para(&if i < 2 { [control, run(words)].concat() } else { [run(words), control].concat() }));
    }
    let d = open(&docx_with(&body, "Lunch", styles(), "", &parts));
    let fields = crate::forms::fields(&d).concat();
    let said: Vec<_> = fields.iter().map(|f| (f.kind, f.tu.as_deref().unwrap_or(""), f.checked)).collect();
    use crate::forms::FieldKind::*;
    assert_eq!(fields.len(), 4, "{said:?}");
    assert_eq!((fields[0].kind, fields[0].checked, fields[1].checked), (Radio, Some(true), Some(false)), "{said:?}");
    assert_eq!(fields[0].field, fields[1].field, "one question");
    assert_eq!((fields[2].kind, fields[2].tu.as_deref()), (Text, Some("Town")), "{said:?}");
    assert_eq!((fields[3].kind, fields[3].tu.as_deref()), (Combo, Some("Day")), "{said:?}");
}

/// A text field of the Control Toolbox, shown by a picture with `style` more, and its parts under `part`.
fn toolbox_text(part: usize, name: &str, style: &str) -> (String, Vec<(&'static str, &'static str, String)>) {
    let page = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let ocx = format!(r#"<ax:ocx xmlns:ax="http://schemas.microsoft.com/office/2006/activeX" xmlns:r="{page}" ax:classid="{{5512D11A-5CC6-11CF-8D67-00AA00BDCE1D}}" ax:persistence="persistStream" r:id="rId1"/>"#);
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2006/relationships/activeXControlBinary" Target="b1.bin"/></Relationships>"#;
    let html = format!(r#"<INPUT TYPE="text" NAME="{name}" VALUE="Leeds">"#);
    let control = format!(r#"<w:r><w:object><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="c1" style="width:90pt;height:18pt{style}"/><w:control r:id="part{part}" w:name="{name}" w:shapeid="c1"/></w:object></w:r>"#);
    let parts = vec![("word/b1.xml", "control", ocx), ("word/_rels/b1.xml.rels", "other", rels.to_string()), ("word/b1.bin", "other", html.chars().flat_map(|c| [c, '\0']).collect())];
    (control, parts)
}

#[test]
fn controls_in_boxes_tables_and_turned_pictures_are_form_fields() {
    let (plain, parts) = toolbox_text(0, "town", "");
    let (turned, _) = toolbox_text(0, "town", ";rotation:90");
    let (placed, _) = toolbox_text(0, "town", ";position:absolute;margin-left:20pt;margin-top:10pt");
    let boxed = format!(r##"<w:p><w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="b" type="#_x0000_t202" style="width:200pt;height:60pt"><v:textbox><w:txbxContent><w:p>{}{plain}</w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r></w:p>"##, run("Town: "));
    let table = format!(r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc>{}</w:tc><w:tc><w:p>{plain}</w:p></w:tc></w:tr></w:tbl>"#, para(&run("Town")));
    let line = |c: &str| para(&[run("Town: "), c.to_string()].concat());
    for (what, body) in [("line", line(&plain)), ("turned", line(&turned)), ("placed", line(&placed)), ("box", boxed), ("table", table)] {
        let d = open(&docx_with(&[body, para(&run("End"))].concat(), "Lunch", styles(), "", &parts));
        let fields = crate::forms::fields(&d).concat();
        let said: Vec<_> = fields.iter().map(|f| (f.kind, f.tu.as_deref().unwrap_or(""))).collect();
        assert_eq!(said, [(crate::forms::FieldKind::Text, "Town")], "{what}: {}", outline(&d));
    }
}

#[test]
fn controls_in_rich_text_are_form_fields_too() {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let control = |html: &str| {
        let class = b"{5512D11A-5CC6-11CF-8D67-00AA00BDCE1D}\0";
        let own: Vec<u8> = html.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut data = [0x0501u32, 2, class.len() as u32].map(u32::to_le_bytes).concat();
        data.extend(class);
        data.extend([0; 8]);
        data.extend((own.len() as u32).to_le_bytes());
        data.extend(own);
        let dot = "89504e470d0a1a0a0000000d4948445200000001000000010806000000";
        format!(r"{{\object\objocx\objw1800\objh360{{\*\objclass Forms}}{{\*\objdata {}}}{{\result{{\pict\picwgoal1800\pichgoal360\pngblip {dot}}}}}}}", hex(&data))
    };
    let town = control(r#"<INPUT TYPE="text" NAME="town" VALUE="Leeds">"#);
    let fish = control(r#"<INPUT TYPE="checkbox" NAME="fish" CHECKED>"#);
    let whole = format!(r"{{\rtf1\ansi{{\fonttbl{{\f0 Arial;}}}}{{\info{{\title Lunch}}}}\deflang1033\lang1033 Town: {town}\par {fish} Fish\par}}");
    let d = open(whole.as_bytes());
    let fields = crate::forms::fields(&d).concat();
    let said: Vec<_> = fields.iter().map(|f| (f.kind, f.tu.as_deref().unwrap_or(""), f.checked)).collect();
    assert_eq!(said, [(crate::forms::FieldKind::Text, "Town", None), (crate::forms::FieldKind::Check, "Fish", Some(true))]);
}

#[path = "word_page_tests.rs"]
mod pages;
