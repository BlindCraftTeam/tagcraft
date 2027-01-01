//! The parts of the .docx a rich text file becomes, and its pictures.

use super::story::Story;
use super::tables::{Font, Letters, Style, Tables, apart, el, escaped};
use super::{Dest, Level, OLD_LISTS, Picture, Reader, number_format};
use std::collections::BTreeMap;

const SPACES: &str = concat!(
    r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
    r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" "#,
    r#"xmlns:w10="urn:schemas-microsoft-com:office:word" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
    r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#
);
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn root(name: &str, attrs: &str, inner: &str) -> String {
    format!("{HEAD}<w:{name} {SPACES}{attrs}>{inner}</w:{name}>")
}

/// How big a picture says it is, in dots.
fn dots(data: &[u8]) -> Option<(i32, i32)> {
    let be = |at: usize| Some(i32::from(*data.get(at)?) << 8 | i32::from(*data.get(at + 1)?));
    if data.starts_with(b"\x89PNG") {
        return Some((be(18)?, be(22)?));
    }
    if !data.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    while *data.get(at)? == 0xFF {
        let kind = *data.get(at + 1)?;
        if matches!(kind, 0xC0..=0xCF) && !matches!(kind, 0xC4 | 0xC8 | 0xCC) {
            return Some((be(at + 7)?, be(at + 5)?));
        }
        at += 2 + usize::try_from(be(at + 2)?).ok()?.max(2);
    }
    None
}

impl Reader<'_> {
    /// Keeps a picture's file and gives its name.
    fn keep_picture(&mut self, ending: &str, data: Vec<u8>) -> String {
        let id = format!("img{}", self.images.len() + 1);
        self.images.push((format!("{id}.{ending}"), data));
        id
    }

    /// The control of a form the picture just read shows: its class, and the file in the file that keeps it
    /// (an embedded object of [MS-OLEDS] §2.2.5).
    fn form_control(&mut self) -> Option<(String, Vec<u8>)> {
        let object = std::mem::take(&mut self.object);
        if object.kind != "ocx" {
            return None;
        }
        let mut rest = &object.data[..];
        let number = |rest: &mut &[u8]| {
            let (four, more) = rest.split_first_chunk::<4>()?;
            *rest = more;
            Some(u32::from_le_bytes(*four))
        };
        number(&mut rest)?;
        (number(&mut rest)? == 2).then_some(())?;
        let mut names = Vec::new();
        for _ in 0..3 {
            let long = number(&mut rest)? as usize;
            names.push(String::from_utf8_lossy(rest.get(..long)?).trim_end_matches('\0').to_string());
            rest = &rest[long..];
        }
        let long = number(&mut rest)? as usize;
        Some((names.swap_remove(0), rest[..long.min(rest.len())].to_vec()))
    }

    pub(super) fn end_picture(&mut self, p: Picture) {
        if p.data.len() < 8 {
            return;
        }
        // Its size in twentieths of a point: as it is meant to be, or else its own.
        let twips = |goal: i32, own: i32, dots: i32| match (goal, own) {
            (g, _) if g > 0 => f64::from(g),
            (_, o) if o > 0 && matches!(p.kind, "wmf" | "emf") => f64::from(o) * 1440.0 / 2540.0,
            (_, o) if o > 0 => f64::from(o) * 15.0,
            _ => f64::from(dots) * 15.0,
        };
        let own = dots(&p.data).unwrap_or((96, 96));
        let (w, h) = (twips(p.goal.0, p.size.0, own.0), twips(p.goal.1, p.size.1, own.1));
        let mut data = p.data;
        let ending = match &data[..4] {
            [0x89, b'P', ..] => "png",
            [0xFF, 0xD8, ..] => "jpeg",
            [b'G', b'I', b'F', _] => "gif",
            [b'B', b'M', ..] => "bmp",
            [0xD7, 0xCD, ..] => "wmf",
            _ => p.kind,
        };
        if ending == "wmf" && data[0] != 0xD7 {
            // The file's own head, which rich text leaves out.
            let mut head = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 0, 0];
            for v in [w, h] {
                head.extend((v.clamp(1.0, 32_000.0) as i16).to_le_bytes());
            }
            head.extend([0xA0, 0x05, 0, 0, 0, 0]);
            let sum = head.as_chunks::<2>().0.iter().fold(0u16, |s, b| s ^ u16::from_le_bytes(*b));
            head.extend(sum.to_le_bytes());
            head.append(&mut data);
            data = head;
        } else if ending == "dib" {
            let word = |at: usize| data.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            let bits = word(12) >> 16;
            let used = if word(32) == 0 && bits <= 8 { 1 << bits } else { word(32).min(256) };
            let from = 14 + word(0).min(1024) + used * 4 + if word(16) == 3 && word(0) == 40 { 12 } else { 0 };
            let mut head = b"BM".to_vec();
            head.extend((data.len() as u32 + 14).to_le_bytes());
            head.extend([0; 4]);
            head.extend(from.to_le_bytes());
            head.append(&mut data);
            data = head;
        }
        let ending = if ending == "dib" { "bmp" } else { ending };
        if ending.is_empty() {
            return;
        }
        let id = self.keep_picture(ending, data);
        let [l, t, r, b] = p.crop.map(f64::from);
        let scale = |s: i32| if s > 0 { f64::from(s) / 100.0 } else { 1.0 };
        let (sw, sh) = ((w - l - r).max(1.0) * scale(p.scale.0), (h - t - b).max(1.0) * scale(p.scale.1));
        match self.s.dest {
            // A picture a shape shows.
            Dest::Words => {
                if let Some(s) = self.shapes.last_mut() {
                    s.pictures.insert(s.name.clone(), id);
                }
                return;
            }
            Dest::ListPicture => {
                self.list_pictures.push(format!(r#"<w:pict><v:shape style="width:{}pt;height:{}pt"><v:imagedata r:id="{id}"/></v:shape></w:pict>"#, sw / 20.0, sh / 20.0));
                return;
            }
            _ => {}
        }
        if let Some((class, whole)) = self.form_control() {
            self.controls.push((class, whole));
            let k = self.controls.len();
            let alt = if p.alt.trim().is_empty() { String::new() } else { format!(r#" alt="{}""#, escaped(&p.alt)) };
            self.put(&format!(
                r#"<w:object><v:shape id="control{k}" style="width:{}pt;height:{}pt"{alt}><v:imagedata r:id="{id}"/></v:shape><w:control r:id="ax{k}" w:shapeid="control{k}"/></w:object>"#,
                sw / 20.0,
                sh / 20.0
            ));
            return;
        }
        self.objects += 1;
        let n = self.objects;
        let share = |v: f64, of: f64| (v / of * 100_000.0).round();
        let crop = if p.crop == [0; 4] { String::new() } else { format!(r#"<a:srcRect l="{}" t="{}" r="{}" b="{}"/>"#, share(l, w), share(t, h), share(r, w), share(b, h)) };
        let (cx, cy) = ((sw * 635.0).round(), (sh * 635.0).round());
        let alt = if p.alt.trim().is_empty() { String::new() } else { format!(r#" descr="{}""#, escaped(&p.alt)) };
        self.put(&format!(
            r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{n}" name="Picture {n}"{alt}/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name=""/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{id}"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{}</pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"#,
            p.line
        ));
    }

    fn styles(&self) -> String {
        let main = self.plain_font.and_then(|n| self.t.fonts.get(&n)).map_or("Times New Roman", |f| f.name.as_str());
        let main = escaped(main);
        let widow = u8::from(self.widows);
        // A file that says none for the whole of it: the one it says most.
        let most = || self.langs_said.iter().filter(|(n, _)| **n != 1024).filter_map(|(n, k)| Some((k, super::langs::tag(*n)?))).max_by_key(|(k, _)| **k).map(|(_, tag)| tag);
        let lang = self.plain_lang.and_then(super::langs::tag).or_else(most).map(|l| format!(r#"<w:lang w:val="{l}"/>"#)).unwrap_or_default();
        let mut x = format!(
            r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{main}" w:hAnsi="{main}" w:eastAsia="{main}" w:cs="{main}"/><w:sz w:val="24"/><w:szCs w:val="24"/>{lang}</w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:widowControl w:val="{widow}"/></w:pPr></w:pPrDefault></w:docDefaults>"#
        );
        if !self.t.styles.contains_key(&(0, 0)) {
            x.push_str(r#"<w:style w:type="paragraph" w:default="1" w:styleId="P0"><w:name w:val="Normal"/></w:style>"#);
        }
        for ((kind, n), s) in &self.t.styles {
            let base = s.based.filter(|b| b != n).and_then(|b| Some((b, self.t.style(*kind, b)?))).filter(|(b, _)| !self.in_a_ring(*kind, *b, *n));
            let none = Style::default();
            let under = base.map_or(&none, |b| b.1);
            let (letter, name) = if *kind == 0 { ("P", "paragraph") } else { ("C", "character") };
            let first = if *kind == 0 && *n == 0 { r#" w:default="1""# } else { "" };
            x.push_str(&format!(r#"<w:style w:type="{name}"{first} w:styleId="{letter}{n}">"#));
            x.push_str(&el("name", if s.name.is_empty() { "Normal" } else { s.name.split(',').next().unwrap_or("") }));
            if let Some((b, _)) = base {
                x.push_str(&el("basedOn", format!("{letter}{b}")));
            }
            if let Some(next) = s.next.filter(|v| *kind == 0 && self.t.styles.contains_key(&(0, *v))) {
                x.push_str(&el("next", format!("P{next}")));
            }
            if *kind == 0 {
                x.push_str(&format!("<w:pPr>{}{}", apart(&self.t.para(&s.para), &self.t.para(&under.para)), Tables::tabs(&s.para, &under.para)));
                if let Some((id, level)) = s.para.list.filter(|l| l.0 != 0) {
                    x.push_str(&format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{id}"/></w:numPr>"#));
                }
                x.push_str("</w:pPr>");
            }
            x.push_str(&format!("<w:rPr>{}</w:rPr></w:style>", apart(&self.t.letters(&s.letters), &self.t.letters(&under.letters))));
        }
        root("styles", "", &x)
    }

    /// Whether style `n` is under itself by way of `b`.
    fn in_a_ring(&self, kind: u8, b: i32, n: i32) -> bool {
        let mut at = Some(b);
        for _ in 0..200 {
            match at {
                Some(v) if v == n => return true,
                Some(v) => at = self.t.style(kind, v).and_then(|s| s.based).filter(|u| *u != v),
                None => return false,
            }
        }
        true
    }

    fn level(&self, n: usize, l: &Level) -> String {
        let mut x = format!(r#"<w:lvl w:ilvl="{n}"><w:start w:val="{}"/>{}"#, l.start.max(0), el("numFmt", number_format(l.format)));
        if l.no_restart {
            x.push_str(&el("lvlRestart", 0));
        }
        if l.legal {
            x.push_str("<w:isLgl/>");
        }
        x.push_str(&el("suff", ["tab", "space", "nothing"].get(l.follow as usize).unwrap_or(&"tab")));
        x.push_str(&el("lvlText", &l.text));
        if let Some(p) = l.picture.filter(|p| (*p as usize) < self.list_pictures.len()) {
            x.push_str(&el("lvlPicBulletId", p));
        }
        if let Some((space, indent)) = l.old {
            x.push_str(&format!(r#"<w:legacy w:legacy="1" w:legacySpace="{space}" w:legacyIndent="{indent}"/>"#));
        }
        x.push_str(&el("lvlJc", ["left", "center", "right"].get(l.jc as usize).unwrap_or(&"left")));
        let set: String = self.t.para(&l.para).into_values().collect();
        let letters: String = self.t.letters(&l.letters).into_values().collect();
        x + &format!("<w:pPr>{set}{}</w:pPr><w:rPr>{letters}</w:rPr></w:lvl>", Tables::tabs(&l.para, &Default::default()))
    }

    fn numbering(&self) -> String {
        let mut x: String = self.list_pictures.iter().enumerate().map(|(n, p)| format!(r#"<w:numPicBullet w:numPicBulletId="{n}">{p}</w:numPicBullet>"#)).collect();
        for (n, l) in self.lists.iter().enumerate() {
            let levels: String = l.levels.iter().enumerate().map(|(n, l)| self.level(n, l)).collect();
            x.push_str(&format!(r#"<w:abstractNum w:abstractNumId="{n}">{}{levels}</w:abstractNum>"#, el("multiLevelType", if l.simple { "singleLevel" } else { "multilevel" })));
        }
        for (k, o) in self.olds.iter().enumerate() {
            let quoted = |s: &str| s.replace('%', "%%");
            let mut letters = Letters::default();
            letters.fonts[0] = o.font;
            let text = if o.bullet { if o.before.is_empty() { "\u{2022}".into() } else { o.before.clone() } } else { format!("{}%1{}", quoted(&o.before), quoted(&o.after)) };
            let l = Level { format: if o.bullet { 23 } else { o.format.max(0) }, start: o.start, text, letters, ..Level::default() };
            x.push_str(&format!(r#"<w:abstractNum w:abstractNumId="{}">{}{}</w:abstractNum>"#, self.lists.len() + k, el("multiLevelType", "singleLevel"), self.level(0, &l)));
        }
        for o in &self.overrides {
            let Some(n) = self.lists.iter().position(|l| l.id == o.list) else { continue };
            let starts: String = o.starts.iter().map(|(k, v)| format!(r#"<w:lvlOverride w:ilvl="{k}"><w:startOverride w:val="{v}"/></w:lvlOverride>"#)).collect();
            let own: String = o.levels.iter().map(|(k, l)| format!(r#"<w:lvlOverride w:ilvl="{k}">{}</w:lvlOverride>"#, self.level(*k, l))).collect();
            x.push_str(&format!(r#"<w:num w:numId="{}"><w:abstractNumId w:val="{n}"/>{starts}{own}</w:num>"#, o.n));
        }
        for k in 0..self.olds.len() {
            x.push_str(&format!(r#"<w:num w:numId="{}"><w:abstractNumId w:val="{}"/></w:num>"#, OLD_LISTS + k as i32, self.lists.len() + k));
        }
        root("numbering", "", &x)
    }

    fn font_table(&self) -> String {
        let one = |f: &Font| {
            let alt = if f.alt.is_empty() { String::new() } else { el("altName", &f.alt) };
            format!(r#"<w:font w:name="{}">{alt}<w:charset w:val="{:02X}"/>{}</w:font>"#, escaped(&f.name), f.charset & 255, el("family", if f.family.is_empty() { "auto" } else { f.family }))
        };
        root("fonts", "", &self.t.fonts.values().map(one).collect::<String>())
    }

    pub(super) fn package(mut self) -> Vec<u8> {
        while self.stories.len() > 1 {
            self.stories.pop();
        }
        let mut story: Story = self.stories.pop().unwrap_or_default();
        let last = story.last_section().unwrap_or_else(|| self.section_xml());
        let blocks = story.done(&self.s.para, &self.s.letters, &self.t);
        let (page, behind) = match &self.background {
            Some((c, shape)) => (format!(r#"<w:background w:color="{}">{shape}</w:background>"#, c.trim_start_matches('#')), true),
            None => (String::new(), false),
        };
        let mut parts: Vec<(String, &str, String, String)> = Vec::new();
        let body = root("document", "", &format!("{page}<w:body>{blocks}{last}</w:body>"));
        parts.push(("numbering".into(), "numbering", "rNum".into(), self.numbering()));
        parts.push(("styles".into(), "styles", "rSty".into(), self.styles()));
        parts.push(("fontTable".into(), "fontTable", "rFon".into(), self.font_table()));
        for (name, end) in [("footnotes", false), ("endnotes", true)] {
            let tag = if end { "endnote" } else { "footnote" };
            let mine: String = self.notes.iter().enumerate().filter(|(_, n)| n.0 == end).map(|(k, n)| format!(r#"<w:{tag} w:id="{}">{}</w:{tag}>"#, k + 1, n.1)).collect();
            if !mine.is_empty() {
                parts.push((name.into(), name, format!("r{name}"), root(name, "", &mine)));
            }
        }
        for (k, (kind, xml)) in self.headers.iter().enumerate() {
            let tag = if *kind == "header" { "hdr" } else { "ftr" };
            parts.push((format!("part{}", k + 1), kind, format!("part{}", k + 1), root(tag, "", xml)));
        }
        let mut settings = std::mem::take(&mut self.settings);
        if behind {
            settings.insert("displayBackgroundShape", "<w:displayBackgroundShape/>".into());
        }
        let compat: String = self.compat.iter().map(|c| format!("<w:{c}/>")).collect();
        let settings: String = settings.into_values().collect();
        parts.push(("settings".into(), "settings", "rSet".into(), root("settings", "", &format!("{settings}<w:compat>{compat}<w:compatSetting w:name=\"overrideTableStyleFontSizeAndJustification\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"1\"/></w:compat>"))));

        let link = |id: &str, kind: &str, to: &str| format!(r#"<Relationship Id="{id}" Type="{OFFICE}/{kind}" Target="{to}"/>"#);
        let links = |inner: &str| format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{inner}</Relationships>"#);
        let pictures: String = self.images.iter().map(|(n, _)| link(n.split('.').next().unwrap_or(""), "image", &format!("media/{n}"))).collect();
        let pictures = (1..=self.controls.len()).fold(pictures, |p, k| p + &link(&format!("ax{k}"), "control", &format!("activeX/activeX{k}.xml")));
        let mut kinds = String::new();
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        for (name, kind, _, xml) in &parts {
            kinds.push_str(&format!(r#"<Override PartName="/word/{name}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#));
            files.push((format!("word/{name}.xml"), xml.clone().into_bytes()));
            if !pictures.is_empty() {
                files.push((format!("word/_rels/{name}.xml.rels"), links(&pictures).into_bytes()));
            }
        }
        for (ending, kind) in [("png", "png"), ("jpeg", "jpeg"), ("gif", "gif"), ("bmp", "bmp"), ("wmf", "x-wmf"), ("emf", "x-emf")] {
            kinds.push_str(&format!(r#"<Default Extension="{ending}" ContentType="image/{kind}"/>"#));
        }
        let all: String = parts.iter().map(|(name, kind, id, _)| link(id, kind, &format!("{name}.xml"))).collect();
        files.push(("word/_rels/document.xml.rels".into(), links(&(all + &pictures)).into_bytes()));
        files.push(("word/document.xml".into(), body.into_bytes()));
        for (k, (class, whole)) in self.controls.into_iter().enumerate() {
            let at = format!("activeX{}", k + 1);
            let ocx = format!(r#"{HEAD}<ax:ocx xmlns:ax="http://schemas.microsoft.com/office/2006/activeX" xmlns:r="{OFFICE}" ax:classid="{}" ax:persistence="persistStorage" r:id="rId1"/>"#, escaped(&class));
            let bin = format!(r#"<Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2006/relationships/activeXControlBinary" Target="{at}.bin"/>"#);
            files.push((format!("word/activeX/{at}.xml"), ocx.into_bytes()));
            files.push((format!("word/activeX/_rels/{at}.xml.rels"), links(&bin).into_bytes()));
            files.push((format!("word/activeX/{at}.bin"), whole));
        }
        files.extend(self.images.into_iter().map(|(n, d)| (format!("word/media/{n}"), d)));
        let tags: BTreeMap<&str, &str> = [("title", "dc:title"), ("subject", "dc:subject"), ("author", "dc:creator"), ("keywords", "cp:keywords"), ("doccomm", "dc:description")].into();
        let core: String = self.info.iter().filter_map(|(k, v)| Some(format!("<{0}>{1}</{0}>", tags.get(k)?, escaped(v)))).collect();
        files.push(("docProps/core.xml".into(), format!(r#"{HEAD}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/">{core}</cp:coreProperties>"#).into_bytes()));
        let top = link("rId1", "officeDocument", "word/document.xml") + r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>"#;
        files.push(("_rels/.rels".into(), links(&top).into_bytes()));
        files.insert(
            0,
            (
                "[Content_Types].xml".into(),
                format!(
                    r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{kinds}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#
                )
                .into_bytes(),
            ),
        );
        zip(&files)
    }
}

/// Files in a zip, not made smaller: it is read again at once.
fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let table: Vec<u32> = (0..256u32).map(|n| (0..8).fold(n, |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ c >> 1 } else { c >> 1 })).collect();
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let sum = !data.iter().fold(!0u32, |c, b| table[((c ^ u32::from(*b)) & 255) as usize] ^ c >> 8);
        let at = out.len() as u32;
        let size = (data.len() as u32).to_le_bytes();
        let mut about = vec![20, 0, 0, 8, 0, 0, 0, 0, 0x21, 0];
        about.extend(sum.to_le_bytes());
        about.extend(size);
        about.extend(size);
        about.extend((name.len() as u16).to_le_bytes());
        about.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(data);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&about);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (from, size, n) = (out.len() as u32, list.len() as u32, files.len() as u16);
    out.append(&mut list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(from.to_le_bytes());
    out.extend([0, 0]);
    out
}
