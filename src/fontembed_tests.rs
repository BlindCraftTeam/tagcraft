use super::*;

// ---------------------------------------------------------------------------------------------
// Test fonts: Hack (TrueType, built into egui) and Testy, a tiny CFF font made here with an
// accented letter built from two others.

fn hack() -> Vec<u8> {
    let defs = egui::FontDefinitions::default();
    (*defs.font_data["Hack"].font).as_ref().to_vec()
}

fn be16(v: &mut Vec<u8>, x: u16) {
    v.extend(x.to_be_bytes());
}

fn be32(v: &mut Vec<u8>, x: u32) {
    v.extend(x.to_be_bytes());
}

/// Testy: .notdef, A, acute, Aacute (A with acute, as an accented-letter charstring), B.
/// Advances (1/1000 em) match Helvetica's: A 667, acute 333, Aacute 667, B 667.
fn testy(fs_type: u16) -> Vec<u8> {
    testy_otf(fs_type, false)
}

/// Testy as a CID-keyed font (as Chinese, Japanese and Korean fonts are): the same glyphs under
/// CIDs 10, 20, 30, 40, with two font DICTs. Glyphs 3 and 4 use the second, whose charstring
/// widths count from 100 (nominalWidthX), and glyph 4 draws with a local subroutine.
fn testy_cid() -> Vec<u8> {
    testy_otf(0, true)
}

fn testy_otf(fs_type: u16, cid: bool) -> Vec<u8> {
    // charstrings: width (the same as hmtx's), a little square, endchar
    let num = |v: i64| -> Vec<u8> { if (-107..=107).contains(&v) { vec![(v + 139) as u8] } else { vec![((v - 108) / 256 + 247) as u8, ((v - 108) % 256) as u8] } };
    let shape = |w: i64| [num(w), vec![149, 149, 21, 169, 139, 5, 14]].concat();
    let accented = [num(667), vec![139, 139, 204, 247, 86, 14]].concat();
    let cs: Vec<Vec<u8>> = vec![[num(500), vec![14]].concat(), shape(667), shape(333), accented, shape(667)];
    let index = |items: &[Vec<u8>]| -> Vec<u8> {
        let mut v = vec![];
        be16(&mut v, items.len() as u16);
        if items.is_empty() {
            return v;
        }
        v.push(4);
        let mut o = 1u32;
        be32(&mut v, o);
        for i in items {
            o += i.len() as u32;
            be32(&mut v, o);
        }
        for i in items {
            v.extend(i);
        }
        v
    };
    let names = index(&[b"Testy-Regular".to_vec()]);
    let strings = index(&[b"A".to_vec(), b"acute".to_vec(), b"Aacute".to_vec(), b"B".to_vec()]);
    let gsubrs = index(&[]);
    let mut charset = vec![0u8];
    for sid in 391..395u16 {
        be16(&mut charset, sid);
    }
    let private = vec![139, 20, 139, 21];
    let charstrings = index(&cs);
    let top = |cs_off: i64, charset_off: i64, priv_off: i64| -> Vec<u8> {
        let i5 = |n: i64| { let b = (n as i32).to_be_bytes(); vec![29, b[0], b[1], b[2], b[3]] };
        let mut t = vec![];
        t.extend(i5(charset_off));
        t.push(15);
        t.extend(i5(cs_off));
        t.push(17);
        t.extend(i5(private.len() as i64));
        t.extend(i5(priv_off));
        t.push(18);
        t
    };
    let top_len = index(&[top(0, 0, 0)]).len();
    let start = 4 + names.len() + top_len + strings.len() + gsubrs.len();
    let charset_off = start;
    let cs_off = charset_off + charset.len();
    let priv_off = cs_off + charstrings.len();
    let mut cff = vec![1, 0, 4, 4];
    cff.extend(&names);
    cff.extend(index(&[top(cs_off as i64, charset_off as i64, priv_off as i64)]));
    cff.extend(&strings);
    cff.extend(&gsubrs);
    cff.extend(&charset);
    cff.extend(&charstrings);
    cff.extend(&private);
    if cid {
        cff = testy_cid_cff(&index, &num);
    }

    let mut head = vec![];
    be32(&mut head, 0x00010000);
    be32(&mut head, 0x00010000);
    be32(&mut head, 0);
    be32(&mut head, 0x5F0F3CF5);
    be16(&mut head, 0);
    be16(&mut head, 1000);
    head.extend([0u8; 16]);
    for v in [0i16, -200, 700, 800] {
        be16(&mut head, v as u16);
    }
    be16(&mut head, 0);
    be16(&mut head, 8);
    be16(&mut head, 2);
    be16(&mut head, 0);
    be16(&mut head, 0);
    let mut hhea = vec![];
    be32(&mut hhea, 0x00010000);
    for v in [800i16, -200, 0] {
        be16(&mut hhea, v as u16);
    }
    be16(&mut hhea, 667);
    hhea.extend([0u8; 6]);
    be16(&mut hhea, 1);
    hhea.extend([0u8; 12]);
    be16(&mut hhea, 0);
    be16(&mut hhea, 5);
    let mut hmtx = vec![];
    for w in [500u16, 667, 333, 667, 667] {
        be16(&mut hmtx, w);
        be16(&mut hmtx, 0);
    }
    let mut maxp = vec![];
    be32(&mut maxp, 0x00005000);
    be16(&mut maxp, 5);
    // cmap format 4: A, B, acute, Aacute
    let segs: [(u16, u16); 5] = [(0x41, 1), (0x42, 4), (0xB4, 2), (0xC1, 3), (0xFFFF, 0)];
    let mut sub = vec![];
    be16(&mut sub, 4);
    be16(&mut sub, (16 + 8 * segs.len()) as u16);
    be16(&mut sub, 0);
    be16(&mut sub, (2 * segs.len()) as u16);
    be16(&mut sub, 8);
    be16(&mut sub, 2);
    be16(&mut sub, 2);
    for (c, _) in segs {
        be16(&mut sub, c);
    }
    be16(&mut sub, 0);
    for (c, _) in segs {
        be16(&mut sub, c);
    }
    for (c, g) in segs {
        be16(&mut sub, if c == 0xFFFF { 1 } else { g.wrapping_sub(c) });
    }
    for _ in segs {
        be16(&mut sub, 0);
    }
    let mut cmap = vec![];
    be16(&mut cmap, 0);
    be16(&mut cmap, 1);
    be16(&mut cmap, 3);
    be16(&mut cmap, 1);
    be32(&mut cmap, 12);
    cmap.extend(sub);
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[4..6].copy_from_slice(&400u16.to_be_bytes());
    os2[8..10].copy_from_slice(&fs_type.to_be_bytes());
    os2[42..46].copy_from_slice(&1u32.to_be_bytes());
    os2[62..64].copy_from_slice(&0x40u16.to_be_bytes());
    os2[88..90].copy_from_slice(&700u16.to_be_bytes());
    let mut name = vec![];
    let recs: [(u16, &str); 4] = [(1, "Testy"), (2, "Regular"), (4, "Testy Regular"), (6, "Testy-Regular")];
    be16(&mut name, 0);
    be16(&mut name, recs.len() as u16);
    be16(&mut name, (6 + 12 * recs.len()) as u16);
    let mut strs = vec![];
    for (id, t) in recs {
        let u: Vec<u8> = t.encode_utf16().flat_map(|c| c.to_be_bytes()).collect();
        for v in [3u16, 1, 0x409, id, u.len() as u16, strs.len() as u16] {
            be16(&mut name, v);
        }
        strs.extend(u);
    }
    name.extend(strs);
    let mut post = vec![];
    be32(&mut post, 0x00030000);
    post.extend([0u8; 28]);
    build_sfnt(u32::from_be_bytes(*b"OTTO"), vec![(*b"CFF ", cff), (*b"head", head), (*b"hhea", hhea), (*b"hmtx", hmtx), (*b"maxp", maxp), (*b"cmap", cmap), (*b"OS/2", os2), (*b"name", name), (*b"post", post)])
}

/// The CFF of testy_cid.
fn testy_cid_cff(index: &dyn Fn(&[Vec<u8>]) -> Vec<u8>, num: &dyn Fn(i64) -> Vec<u8>) -> Vec<u8> {
    let i5 = |n: i64| { let b = (n as i32).to_be_bytes(); vec![29, b[0], b[1], b[2], b[3]] };
    let shape = |w: i64| [num(w), vec![149, 149, 21, 169, 139, 5, 14]].concat();
    // glyph 4: rmoveto in local subroutine 0 (operand -107 with the bias), then rlineto
    let cs: Vec<Vec<u8>> = vec![[num(500), vec![14]].concat(), shape(667), shape(333), shape(667 - 100), [num(667 - 100), vec![32, 10, 169, 139, 5, 14]].concat()];
    let names = index(&[b"TestyCID-Regular".to_vec()]);
    let strings = index(&[b"Adobe".to_vec(), b"Identity".to_vec()]);
    let gsubrs = index(&[]);
    let mut charset = vec![0u8];
    for c in [10u16, 20, 30, 40] {
        be16(&mut charset, c);
    }
    // FDSelect format 3: glyphs 0-2 font DICT 0, 3-4 font DICT 1
    let fdselect = vec![3, 0, 2, 0, 0, 0, 0, 3, 1, 0, 5];
    let charstrings = index(&cs);
    let priv0 = vec![139, 20, 139, 21];
    let lsubrs = index(&[vec![149, 149, 21, 11]]);
    // nominalWidthX 100, Subrs right after this DICT (it's 2 + 2 + 5 + 1 bytes long)
    let mut priv1 = vec![139, 20, 239, 21];
    priv1.extend(i5(10));
    priv1.push(19);
    let top = |charset_off: i64, fdsel_off: i64, cs_off: i64, fda_off: i64| -> Vec<u8> {
        let mut t = vec![];
        t.extend(i5(391));
        t.extend(i5(392));
        t.extend(i5(0));
        t.extend([12, 30]);
        t.extend(i5(41));
        t.extend([12, 34]);
        t.extend(i5(charset_off));
        t.push(15);
        t.extend(i5(cs_off));
        t.push(17);
        t.extend(i5(fda_off));
        t.extend([12, 36]);
        t.extend(i5(fdsel_off));
        t.extend([12, 37]);
        t
    };
    let fd = |size: usize, off: usize| [i5(size as i64), i5(off as i64), vec![18]].concat();
    let top_len = index(&[top(0, 0, 0, 0)]).len();
    let charset_off = 4 + names.len() + top_len + strings.len() + gsubrs.len();
    let fdsel_off = charset_off + charset.len();
    let cs_off = fdsel_off + fdselect.len();
    let fda_off = cs_off + charstrings.len();
    let fda_len = index(&[fd(0, 0), fd(0, 0)]).len();
    let p0 = fda_off + fda_len;
    let p1 = p0 + priv0.len();
    let mut cff = vec![1, 0, 4, 4];
    cff.extend(&names);
    cff.extend(index(&[top(charset_off as i64, fdsel_off as i64, cs_off as i64, fda_off as i64)]));
    cff.extend(&strings);
    cff.extend(&gsubrs);
    cff.extend(&charset);
    cff.extend(&fdselect);
    cff.extend(&charstrings);
    cff.extend(index(&[fd(priv0.len(), p0), fd(priv1.len(), p1)]));
    cff.extend(&priv0);
    cff.extend(&priv1);
    cff.extend(&lsubrs);
    cff
}

/// A folder of test fonts, removed when dropped.
struct Fonts(PathBuf);

impl Fonts {
    fn new(files: &[(&str, Vec<u8>)]) -> Fonts {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("tagcraft-fonts-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, b) in files {
            std::fs::write(dir.join(n), b).unwrap();
        }
        Fonts(dir)
    }

    fn faces(&self) -> Vec<Face> {
        scan(&[self.0.clone()])
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A one-page PDF showing `text` in the font `font` (resource F1), plus `extra` fonts in the
/// page's resources that the content never selects, and `field` as the form's default font.
fn pdf(font: Dictionary, text: &[u8], extra: Option<Dictionary>, field: bool) -> PdfDoc {
    use lopdf::Document;
    let mut doc = Document::with_version("1.7");
    let mut font = font;
    // streams can't be direct objects
    let keys: Vec<Vec<u8>> = font.iter().filter(|(_, v)| matches!(v, Object::Stream(_))).map(|(k, _)| k.clone()).collect();
    for k in keys {
        let v = font.get(&k).unwrap().clone();
        let r = doc.add_object(v);
        font.set(k, Object::Reference(r));
    }
    let f1 = doc.add_object(Object::Dictionary(font));
    let mut fonts = Dictionary::new();
    fonts.set("F1", Object::Reference(f1));
    if let Some(e) = extra {
        fonts.set("F2", Object::Reference(doc.add_object(Object::Dictionary(e))));
    }
    let mut ops = b"BT /F1 12 Tf 72 700 Td ".to_vec();
    let mut hex = String::new();
    for b in text {
        hex.push_str(&format!("{b:02X}"));
    }
    ops.extend(format!("<{hex}> Tj ET").as_bytes());
    let content = doc.add_object(Stream::new(Dictionary::new(), ops));
    let pages_id = doc.new_object_id();
    let mut res = Dictionary::new();
    res.set("Font", Object::Dictionary(fonts.clone()));
    let mut page = Dictionary::new();
    page.set("Type", Object::Name(b"Page".to_vec()));
    page.set("Parent", Object::Reference(pages_id));
    page.set("MediaBox", Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]));
    page.set("Contents", Object::Reference(content));
    page.set("Resources", Object::Dictionary(res));
    let page = doc.add_object(Object::Dictionary(page));
    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name(b"Pages".to_vec()));
    pages.set("Kids", Object::Array(vec![Object::Reference(page)]));
    pages.set("Count", Object::Integer(1));
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let mut cat = Dictionary::new();
    cat.set("Type", Object::Name(b"Catalog".to_vec()));
    cat.set("Pages", Object::Reference(pages_id));
    if field {
        let mut dr = Dictionary::new();
        dr.set("Font", Object::Dictionary(fonts));
        let mut af = Dictionary::new();
        af.set("Fields", Object::Array(vec![]));
        af.set("DR", Object::Dictionary(dr));
        cat.set("AcroForm", Object::Dictionary(af));
    }
    let cat = doc.add_object(Object::Dictionary(cat));
    doc.trailer.set("Root", Object::Reference(cat));
    let mut buf = vec![];
    doc.save_to(&mut buf).unwrap();
    PdfDoc::load(buf, None).unwrap()
}

fn simple(sub: &str, base: &str, enc: Option<&str>) -> Dictionary {
    let mut f = Dictionary::new();
    f.set("Type", Object::Name(b"Font".to_vec()));
    f.set("Subtype", Object::Name(sub.as_bytes().to_vec()));
    f.set("BaseFont", Object::Name(base.as_bytes().to_vec()));
    if let Some(e) = enc {
        f.set("Encoding", Object::Name(e.as_bytes().to_vec()));
    }
    f
}

fn font_of(d: &PdfDoc) -> Dictionary {
    let n = d.doc.objects.values().find_map(|o| match o {
        Object::Dictionary(x) if get_name(&d.doc, x, b"Type").as_deref() == Some("Font") && get_name(&d.doc, x, b"Subtype").as_deref() != Some("CIDFontType2") && x.get(b"BaseFont").is_ok() && get_dict(&d.doc, x, b"FontDescriptor").is_some() || matches!(o, Object::Dictionary(x) if get_name(&d.doc, x, b"Subtype").as_deref() == Some("Type0")) => Some(x.clone()),
        _ => None,
    });
    n.expect("a font")
}

fn widths_reported(d: &PdfDoc) -> Vec<String> {
    let r = crate::checks::run(d, Default::default());
    let v: BTreeSet<String> = r.issues.iter().filter(|i| i.check == "Glyph widths").map(|i| i.msg.clone()).collect();
    v.into_iter().collect()
}

fn not_embedded(d: &PdfDoc) -> usize {
    let r = crate::checks::run(d, Default::default());
    // fonts reported (a font can be reported more than once)
    let v: BTreeSet<String> = r.issues.iter().filter(|i| i.msg.starts_with("Font not embedded")).map(|i| i.msg.clone()).collect();
    v.len()
}

#[test]
fn font_names_match_the_way_font_names_do() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack()), ("Testy.otf", testy(0))]);
    let faces = fonts.faces();
    assert_eq!(faces.len(), 2);
    let hack = faces.iter().position(|f| f.ps == "Hack-Regular").unwrap();
    let testy = faces.iter().position(|f| f.ps == "Testy-Regular").unwrap();
    assert!(faces[testy].cff && !faces[hack].cff);
    for n in ["Hack-Regular", "ABCDEF+Hack-Regular", "Hack", "Hack,Regular", "hack regular"] {
        assert_eq!(find(&faces, n), Some(hack), "{n}");
    }
    for n in ["Testy", "Testy-Regular", "QWERTY+Testy"] {
        assert_eq!(find(&faces, n), Some(testy), "{n}");
    }
    assert_eq!(find(&faces, "Hackers"), None);
    assert_eq!(find(&faces, "Times-Roman"), None);
}

#[test]
fn a_font_found_by_its_own_name_is_embedded_cut_down_with_its_widths_kept() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    let mut f = simple("TrueType", "Hack-Regular", Some("WinAnsiEncoding"));
    f.set("FirstChar", Object::Integer(65));
    f.set("LastChar", Object::Integer(66));
    f.set("Widths", Object::Array(vec![Object::Integer(602), Object::Integer(602)]));
    let mut d = pdf(f, b"AB", Some(simple("Type1", "Times-Roman", None)), false);
    assert_eq!(not_embedded(&d), 1, "only the font the text selects is reported");
    let needs = needs(&d);
    assert_eq!(needs.len(), 1, "a font the content never selects isn't needed");
    let choices = default_choices(&needs, &faces);
    let msg = embed(&mut d, &choices, &faces);
    assert_eq!(msg, "1 font embedded: Hack-Regular.");
    assert_eq!(not_embedded(&d), 0);
    assert!(widths_reported(&d).is_empty(), "{:?}", widths_reported(&d));
    let fd = font_of(&d);
    let base = get_name(&d.doc, &fd, b"BaseFont").unwrap();
    assert!(base.ends_with("+Hack-Regular") && base.len() == 19, "{base}");
    // every code WinAnsi can show gets its glyph; the PDF's widths for the ones it had
    let first = get_int(&d.doc, &fd, b"FirstChar").unwrap() as usize;
    assert_eq!(first, 32);
    let w = fd.get(b"Widths").unwrap().as_array().unwrap();
    assert_eq!((w[65 - first].as_i64().unwrap(), w[66 - first].as_i64().unwrap()), (602, 602));
    let desc = get_dict(&d.doc, &fd, b"FontDescriptor").unwrap().clone();
    assert_eq!(get_name(&d.doc, &desc, b"FontName").as_deref(), Some(base.as_str()));
    let Some(Object::Stream(s)) = get(&d.doc, &desc, b"FontFile2") else { panic!("no FontFile2") };
    let prog = s.decompressed_content().unwrap();
    assert!(prog.len() < hack().len() / 2, "cut down: {} of {}", prog.len(), hack().len());
    let font = FontRef::new(&prog).unwrap();
    let gid = |c: char| font.cmap().unwrap().map_codepoint(c).unwrap().to_u32();
    let loca = |g: u32| {
        let l = font.table_data(Tag::new(b"loca")).unwrap();
        let b = l.as_bytes();
        u32_at(b, 4 * g as usize + 4) - u32_at(b, 4 * g as usize)
    };
    assert!(loca(gid('A')) > 0 && loca(gid('é')) > 0, "glyphs the encoding can show stay");
    assert_eq!(loca(gid('Ж')), 0, "Cyrillic, which a WinAnsi font can't show, is emptied");
    assert_eq!(font.maxp().unwrap().num_glyphs() as usize, FontRef::new(&hack()).unwrap().maxp().unwrap().num_glyphs() as usize, "glyph numbers kept");
    assert!(d.undo());
    assert_eq!(not_embedded(&d), 1, "one undo step");
}

#[test]
fn a_font_that_isnt_installed_is_named_and_left_for_the_user() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    let mut d = pdf(simple("Type1", "Courier", Some("WinAnsiEncoding")), b"AB", None, false);
    let needs = needs(&d);
    let choices = default_choices(&needs, &faces);
    assert_eq!(choices.values().next(), Some(&None));
    let msg = embed(&mut d, &choices, &faces);
    assert_eq!(msg, "1 not embedded: Courier: not on this computer. Install it, or choose a font to use in its place.");
    assert!(!d.undo(), "nothing changed, so nothing to undo");
}

#[test]
fn a_chosen_replacement_is_embedded_under_its_own_name_with_the_pdfs_widths() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    let mut d = pdf(simple("Type1", "Courier", Some("WinAnsiEncoding")), b"AB", None, false);
    let needs = needs(&d);
    let s = suggest(&needs[0], &faces, "", 5);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].1.words(&needs[0]), "2 of the 2 characters used are a different width", "Hack is 602 wide, Courier 600");
    let choices: Choices = [(needs[0].id, Some(s[0].0))].into_iter().collect();
    let msg = embed(&mut d, &choices, &faces);
    assert_eq!(msg, "1 font embedded: Courier as Hack Regular (2 of the 2 characters used are a different width).");
    let fd = font_of(&d);
    assert_eq!(get_name(&d.doc, &fd, b"Subtype").as_deref(), Some("TrueType"));
    assert!(get_name(&d.doc, &fd, b"BaseFont").unwrap().ends_with("+Hack-Regular"));
    let w = fd.get(b"Widths").unwrap().as_array().unwrap();
    let first = get_int(&d.doc, &fd, b"FirstChar").unwrap() as usize;
    assert_eq!((w[65 - first].as_i64().unwrap(), w[66 - first].as_i64().unwrap()), (600, 600), "Courier's widths stay, so the text doesn't move");
    assert_eq!(not_embedded(&d), 0);
    // the checker says what the list of fonts said: the widths differ (PDF/UA-1 7.21.5)
    let w = widths_reported(&d);
    assert_eq!(w.len(), 1);
    assert!(w[0].starts_with("Glyph widths in the font dictionary and the embedded font program differ (") && w[0].ends_with("+Hack-Regular: 2 characters)"), "{w:?}");
}

#[test]
fn a_cff_font_keeps_the_glyphs_an_accented_letter_is_built_from() {
    let fonts = Fonts::new(&[("Testy.otf", testy(0))]);
    let faces = fonts.faces();
    // Helvetica with only Á on the page; Testy matches Helvetica's widths for its four letters
    let mut d = pdf(simple("Type1", "Helvetica", Some("WinAnsiEncoding")), &[0xC1], None, false);
    let needs = needs(&d);
    let s = suggest(&needs[0], &faces, "", 5);
    assert!(s[0].1.exact(), "{}", s[0].1.words(&needs[0]));
    let choices: Choices = [(needs[0].id, Some(s[0].0))].into_iter().collect();
    let msg = embed(&mut d, &choices, &faces);
    assert_eq!(msg, "1 font embedded: Helvetica as Testy Regular.");
    let fd = font_of(&d);
    assert_eq!(get_name(&d.doc, &fd, b"Subtype").as_deref(), Some("Type1"));
    let desc = get_dict(&d.doc, &fd, b"FontDescriptor").unwrap().clone();
    let Some(Object::Stream(s)) = get(&d.doc, &desc, b"FontFile3") else { panic!("no FontFile3") };
    assert_eq!(get_name(&d.doc, &s.dict, b"Subtype").as_deref(), Some("Type1C"));
    let prog = s.decompressed_content().unwrap();
    let cff = read_fonts::ps::cff::CffFontRef::new_cff(&prog, 0, None).unwrap();
    let lens: Vec<usize> = (0..5).map(|g| cff.charstrings().get(g).unwrap().len()).collect();
    // .notdef, A, acute, Aacute, B: all but B are kept (A and acute build Aacute); Testy's
    // four letters are all in WinAnsi, so B is kept too
    assert!(lens[1] > 1 && lens[2] > 1 && lens[3] > 1, "{lens:?}");
    // cut to Aacute only: A and acute come with it, B goes
    let only: BTreeSet<u16> = [3].into_iter().collect();
    let cut = cut_cff(&testy_cff(), Some(&only)).unwrap();
    let c = read_fonts::ps::cff::CffFontRef::new_cff(&cut, 0, None).unwrap();
    let lens: Vec<usize> = (0..5).map(|g| c.charstrings().get(g).unwrap().len()).collect();
    assert_eq!(lens, vec![3, 9, 9, 8, 1], ".notdef stays; B is emptied to a bare endchar");
    assert_eq!(c.charset().unwrap().iter().count(), 5, "glyph names kept");
    // the encoding names Á by the font's own glyph name
    let Some(Object::Dictionary(e)) = get(&d.doc, &fd, b"Encoding").cloned() else { panic!("no encoding") };
    assert_eq!(get_name(&d.doc, &e, b"BaseEncoding").as_deref(), Some("WinAnsiEncoding"));
    assert_eq!(not_embedded(&d), 0);
    assert!(widths_reported(&d).is_empty(), "the CFF widths are measured from its charstrings: {:?}", widths_reported(&d));
}

fn testy_cff() -> Vec<u8> {
    let t = testy(0);
    FontRef::new(&t).unwrap().table_data(Tag::new(b"CFF ")).unwrap().as_bytes().to_vec()
}

#[test]
fn a_font_whose_licence_forbids_embedding_is_left_and_says_why() {
    let fonts = Fonts::new(&[("Testy.otf", testy(2))]);
    let faces = fonts.faces();
    assert!(faces[0].not_allowed().is_some());
    let mut d = pdf(simple("Type1", "Testy", None), b"A", None, false);
    let needs = needs(&d);
    assert_eq!(default_choices(&needs, &faces).values().next(), Some(&None), "not chosen by name");
    assert!(suggest(&needs[0], &faces, "", 5).is_empty(), "not offered in its place");
    let choices: Choices = [(needs[0].id, Some(0))].into_iter().collect();
    assert_eq!(embed(&mut d, &choices, &faces), "1 not embedded: Testy: its licence doesn't allow embedding.");
}

#[test]
fn a_symbol_font_is_only_matched_by_a_symbol_font() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack()), ("Testy.otf", testy(0))]);
    let faces = fonts.faces();
    let d = pdf(simple("Type1", "ZapfDingbats", None), b"4", None, false);
    let needs = needs(&d);
    assert_eq!(needs[0].kind, Kind::Simple { symbolic: true });
    assert!(suggest(&needs[0], &faces, "", 5).is_empty(), "letters fonts would show letters in place of the symbols");
}

#[test]
fn a_form_fields_font_is_embedded_whole() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    let mut d = pdf(simple("TrueType", "Hack-Regular", Some("WinAnsiEncoding")), b"A", None, true);
    let needs = needs(&d);
    assert!(needs[0].whole);
    embed(&mut d, &default_choices(&needs, &faces), &faces);
    let fd = font_of(&d);
    assert_eq!(get_name(&d.doc, &fd, b"BaseFont").as_deref(), Some("Hack-Regular"), "no subset tag: every glyph is there to type with");
    let desc = get_dict(&d.doc, &fd, b"FontDescriptor").unwrap().clone();
    let Some(Object::Stream(s)) = get(&d.doc, &desc, b"FontFile2") else { panic!() };
    let prog = s.decompressed_content().unwrap();
    let font = FontRef::new(&prog).unwrap();
    let g = font.cmap().unwrap().map_codepoint('Ж').unwrap().to_u32() as usize;
    let l = font.table_data(Tag::new(b"loca")).unwrap();
    assert!(u32_at(l.as_bytes(), 4 * g + 4) > u32_at(l.as_bytes(), 4 * g));
}

/// A Type 0 font showing Hack's glyphs by number, with ToUnicode saying which letters.
fn type0(gids_text: &[(u16, char)]) -> Dictionary {
    let mut cmap = String::from("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Adobe-Identity-UCS def /CMapType 2 def 1 begincodespacerange <0000> <FFFF> endcodespacerange ");
    cmap.push_str(&format!("{} beginbfchar ", gids_text.len()));
    for (g, c) in gids_text {
        cmap.push_str(&format!("<{g:04X}> <{:04X}> ", *c as u32));
    }
    cmap.push_str("endbfchar endcmap CMapName currentdict /CMap defineresource pop end end");
    let mut cid = Dictionary::new();
    cid.set("Type", Object::Name(b"Font".to_vec()));
    cid.set("Subtype", Object::Name(b"CIDFontType2".to_vec()));
    cid.set("BaseFont", Object::Name(b"Hack-Regular".to_vec()));
    let mut csi = Dictionary::new();
    csi.set("Registry", Object::string_literal("Adobe"));
    csi.set("Ordering", Object::string_literal("Identity"));
    csi.set("Supplement", Object::Integer(0));
    cid.set("CIDSystemInfo", Object::Dictionary(csi));
    cid.set("DW", Object::Integer(602));
    let mut f = simple("Type0", "Hack-Regular", Some("Identity-H"));
    f.set("DescendantFonts", Object::Array(vec![Object::Dictionary(cid)]));
    f.set("ToUnicode", Object::Stream(Stream::new(Dictionary::new(), cmap.into_bytes())));
    f
}

#[test]
fn a_type0_font_is_embedded_when_the_installed_copy_has_the_same_glyph_numbers() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    let h = hack();
    let font = FontRef::new(&h).unwrap();
    let g = |c: char| font.cmap().unwrap().map_codepoint(c).unwrap().to_u32() as u16;
    let (gh, gi) = (g('H'), g('i'));
    let text: Vec<u8> = [gh, gi].iter().flat_map(|x| x.to_be_bytes()).collect();
    let mut d = pdf(type0(&[(gh, 'H'), (gi, 'i')]), &text, None, false);
    let needs = needs(&d);
    assert_eq!(needs[0].kind, Kind::Cid);
    let msg = embed(&mut d, &default_choices(&needs, &faces), &faces);
    assert_eq!(msg, "1 font embedded: Hack-Regular.");
    assert_eq!(not_embedded(&d), 0);
    let fd = font_of(&d);
    let cid = descendant(&d.doc, &fd).unwrap();
    assert_eq!(get_name(&d.doc, &cid, b"CIDToGIDMap").as_deref(), Some("Identity"));
    assert!(widths_reported(&d).is_empty(), "{:?}", widths_reported(&d));
    // the PDF's glyph numbers aren't this copy's (another version of the font): each CID is
    // sent to this copy's glyph for its text
    let (gq, gz) = (g('Q'), g('Z'));
    let mut d = pdf(type0(&[(gh, 'Q'), (gi, 'Z')]), &text, None, false);
    let other = super::needs(&d);
    let msg = embed(&mut d, &default_choices(&other, &faces), &faces);
    assert_eq!(msg, "1 font embedded: Hack-Regular.");
    assert_eq!(cid_to_gid(&d), vec![(gh as u32, gq), (gi as u32, gz)]);
    assert!(widths_reported(&d).is_empty(), "the checker reads the CIDToGIDMap: {:?}", widths_reported(&d));
}

/// A Type 0 font's CIDToGIDMap stream, as (CID, glyph) for each CID it maps to a glyph.
fn cid_to_gid(d: &PdfDoc) -> Vec<(u32, u16)> {
    let cid = descendant(&d.doc, &font_of(d)).unwrap();
    assert_eq!(get_name(&d.doc, &cid, b"Subtype").as_deref(), Some("CIDFontType2"));
    let Some(Object::Stream(s)) = get(&d.doc, &cid, b"CIDToGIDMap") else { panic!("no CIDToGIDMap stream") };
    let m = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
    m.chunks(2).enumerate().map(|(i, g)| (i as u32, u16::from_be_bytes([g[0], g[1]]))).filter(|(_, g)| *g != 0).collect()
}

/// A Type 0 font with a predefined character map and a CID font of the Adobe-Japan1
/// collection (`cid_sub`: CIDFontType0 or CIDFontType2), with no ToUnicode.
fn japanese(cmap: &str, cid_sub: &str) -> Dictionary {
    let mut cid = Dictionary::new();
    cid.set("Type", Object::Name(b"Font".to_vec()));
    cid.set("Subtype", Object::Name(cid_sub.as_bytes().to_vec()));
    cid.set("BaseFont", Object::Name(b"Hack-Regular".to_vec()));
    let mut csi = Dictionary::new();
    csi.set("Registry", Object::string_literal("Adobe"));
    csi.set("Ordering", Object::string_literal("Japan1"));
    csi.set("Supplement", Object::Integer(6));
    cid.set("CIDSystemInfo", Object::Dictionary(csi));
    cid.set("DW", Object::Integer(602));
    let mut desc = Dictionary::new();
    desc.set("Type", Object::Name(b"FontDescriptor".to_vec()));
    desc.set("FontName", Object::Name(b"Hack-Regular".to_vec()));
    desc.set("Flags", Object::Integer(4));
    cid.set("FontDescriptor", Object::Dictionary(desc));
    let mut f = simple("Type0", &format!("Hack-Regular-{cmap}"), Some(cmap));
    f.set("DescendantFonts", Object::Array(vec![Object::Dictionary(cid)]));
    f
}

#[test]
fn a_cid_font_with_a_predefined_map_and_postscript_outlines_gets_a_truetype_font() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    let h = hack();
    let font = FontRef::new(&h).unwrap();
    let g = |c: char| font.cmap().unwrap().map_codepoint(c).unwrap().to_u32() as u16;
    // UniJIS-UCS2-H: the codes are the text's UCS-2; the CIDs are Adobe-Japan1's
    let mut d = pdf(japanese("UniJIS-UCS2-H", "CIDFontType0"), &[0x00, 0x48, 0x00, 0x69], None, false);
    let needs = needs(&d);
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].problem, None);
    assert_eq!(needs[0].used, [0x48, 0x69].into_iter().collect::<BTreeSet<u32>>());
    let (wh, wi) = (&needs[0].wants[&0x48], &needs[0].wants[&0x69]);
    assert_eq!((wh.ch, wi.ch), (Some('H'), Some('i')), "the text comes from Adobe-Japan1's own map");
    let (ch, ci) = (wh.cid.unwrap(), wi.cid.unwrap());
    assert_ne!((ch, ci), (0x48, 0x69), "Adobe-Japan1 CIDs, not the codes");
    let msg = embed(&mut d, &default_choices(&needs, &faces), &faces);
    assert_eq!(msg, "1 font embedded: Hack-Regular.");
    assert_eq!(cid_to_gid(&d), vec![(ch, g('H')), (ci, g('i'))]);
    let fd = font_of(&d);
    let base = get_name(&d.doc, &fd, b"BaseFont").unwrap();
    assert!(base.ends_with("+Hack-Regular-UniJIS-UCS2-H"), "{base}");
    assert_eq!(get_name(&d.doc, &fd, b"Encoding").as_deref(), Some("UniJIS-UCS2-H"), "the map stays");
    assert_eq!(not_embedded(&d), 0);
    assert!(widths_reported(&d).is_empty(), "{:?}", widths_reported(&d));
}

#[test]
fn a_shift_jis_map_reads_one_and_two_byte_codes() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    // H in one byte, then the hiragana a in two
    let mut d = pdf(japanese("90ms-RKSJ-H", "CIDFontType2"), &[0x48, 0x82, 0xA0], None, false);
    let needs = needs(&d);
    assert_eq!(needs[0].used, [0x48, 0x82A0].into_iter().collect::<BTreeSet<u32>>());
    assert_eq!(needs[0].wants[&0x48].ch, Some('H'));
    assert_eq!(needs[0].wants[&0x82A0].ch, Some('あ'));
    let s = suggest(&needs[0], &faces, "", 5);
    assert_eq!(s[0].1.missing, vec![0x82A0], "Hack has no hiragana");
    let msg = embed(&mut d, &default_choices(&needs, &faces), &faces);
    assert_eq!(msg, "1 font embedded: Hack-Regular (has no glyph for 1 of the 2 characters used).");
    // the checker reports the character the embedded font can't draw
    let r = crate::checks::run(&d, Default::default());
    let missing: Vec<&String> = r.issues.iter().filter(|i| i.check == "Glyphs defined").map(|i| &i.msg).collect();
    assert!(!missing.is_empty() && missing.iter().all(|m| m.starts_with("The embedded font program has no glyph for characters the text shows (") && m.ends_with(": 1 character)")), "{missing:?}");
}

#[test]
fn a_font_used_only_for_invisible_text_needs_no_embedding() {
    // an OCR layer: text render mode 3 draws nothing
    let mut d = pdf(simple("TrueType", "Arial", Some("WinAnsiEncoding")), b"Hi", None, false);
    let content = d.doc.objects.iter().find_map(|(id, o)| match o {
        Object::Stream(s) if s.content.starts_with(b"BT") => Some(*id),
        _ => None,
    }).unwrap();
    if let Ok(Object::Stream(s)) = d.doc.get_object_mut(content) {
        s.set_plain_content(b"BT 3 Tr /F1 12 Tf 72 700 Td <4869> Tj ET".to_vec());
    }
    assert!(needs(&d).is_empty(), "Embed Fonts doesn't offer it");
    assert_eq!(not_embedded(&d), 0, "the checker doesn't ask for it");
    // drawn text in the same font does need it
    if let Ok(Object::Stream(s)) = d.doc.get_object_mut(content) {
        s.set_plain_content(b"BT 3 Tr /F1 12 Tf 72 700 Td <4869> Tj 0 Tr <4869> Tj ET".to_vec());
    }
    assert_eq!(needs(&d).len(), 1);
    assert_eq!(not_embedded(&d), 1);
}

fn lists_reported(d: &PdfDoc) -> Vec<String> {
    let r = crate::checks::run(d, Default::default());
    let v: BTreeSet<String> = r.issues.iter().filter(|i| i.check == "Glyph lists").map(|i| i.msg.clone()).collect();
    v.into_iter().collect()
}

/// The object id of a font's descriptor (following a Type0 font to its CID font).
fn descriptor_id(d: &PdfDoc) -> ObjectId {
    let fd = font_of(d);
    let holder = if get_name(&d.doc, &fd, b"Subtype").as_deref() == Some("Type0") { descendant(&d.doc, &fd).unwrap() } else { fd };
    match holder.get(b"FontDescriptor") {
        Ok(Object::Reference(r)) => *r,
        _ => panic!("descriptor isn't a reference"),
    }
}

#[test]
fn a_cidset_must_list_every_glyph_of_the_embedded_font_and_a_wrong_one_is_removed() {
    let fonts = Fonts::new(&[("Hack-Regular.ttf", hack())]);
    let faces = fonts.faces();
    let h = hack();
    let font = FontRef::new(&h).unwrap();
    let n = font.maxp().unwrap().num_glyphs() as usize;
    let g = |c: char| font.cmap().unwrap().map_codepoint(c).unwrap().to_u32() as u16;
    let (gh, gi) = (g('H'), g('i'));
    let text: Vec<u8> = [gh, gi].iter().flat_map(|x| x.to_be_bytes()).collect();
    let mut d = pdf(type0(&[(gh, 'H'), (gi, 'i')]), &text, None, false);
    let needs = needs(&d);
    embed(&mut d, &default_choices(&needs, &faces), &faces);
    let desc = descriptor_id(&d);
    let set = |cids: &[usize]| {
        let mut bits = vec![0u8; n.div_ceil(8)];
        for c in cids {
            bits[c / 8] |= 0x80 >> (c % 8);
        }
        Object::Stream(Stream::new(Dictionary::new(), bits))
    };
    // every glyph the program has: right (CID 0 doesn't matter)
    let all: Vec<usize> = (0..n).collect();
    d.doc.get_dictionary_mut(desc).unwrap().set("CIDSet", set(&all));
    assert!(lists_reported(&d).is_empty(), "{:?}", lists_reported(&d));
    assert_eq!(fix_glyph_lists(&mut d), "Every CIDSet and CharSet lists exactly the glyphs its font has.");
    // only the glyphs the text uses: wrong, since the program keeps every glyph number
    d.doc.get_dictionary_mut(desc).unwrap().set("CIDSet", set(&[gh as usize, gi as usize]));
    let r = lists_reported(&d);
    assert!(r.len() == 1 && r[0].starts_with("The CIDSet in the font descriptor doesn't list exactly the glyphs in the embedded font program (") && r[0].ends_with("+Hack-Regular)"), "{r:?}");
    let msg = fix_glyph_lists(&mut d);
    assert_eq!(msg, "Removed the glyph list that didn't match the embedded font from 1 font: Hack-Regular.");
    assert!(!d.doc.get_dictionary(desc).unwrap().has(b"CIDSet"));
    assert!(lists_reported(&d).is_empty());
    // one Undo puts it back
    d.undo();
    assert!(d.doc.get_dictionary(desc).unwrap().has(b"CIDSet"));
}

#[test]
fn a_charset_must_name_every_glyph_of_the_embedded_font_and_a_wrong_one_is_removed() {
    let fonts = Fonts::new(&[("Testy.otf", testy(0))]);
    let faces = fonts.faces();
    let mut d = pdf(simple("Type1", "Helvetica", Some("WinAnsiEncoding")), &[0xC1], None, false);
    let needs = needs(&d);
    let s = suggest(&needs[0], &faces, "", 5);
    let choices: Choices = [(needs[0].id, Some(s[0].0))].into_iter().collect();
    embed(&mut d, &choices, &faces);
    let desc = descriptor_id(&d);
    // the embedded program keeps all its glyph names: A, acute, Aacute, B (and .notdef)
    d.doc.get_dictionary_mut(desc).unwrap().set("CharSet", Object::string_literal("/A/Aacute/B/acute"));
    assert!(lists_reported(&d).is_empty(), "{:?}", lists_reported(&d));
    d.doc.get_dictionary_mut(desc).unwrap().set("CharSet", Object::string_literal("/Aacute"));
    let r = lists_reported(&d);
    assert!(r.len() == 1 && r[0].starts_with("The CharSet in the font descriptor doesn't list exactly the glyphs in the embedded font program (") && r[0].ends_with("+Testy-Regular)"), "{r:?}");
    assert_eq!(fix_glyph_lists(&mut d), "Removed the glyph list that didn't match the embedded font from 1 font: Testy-Regular.");
    assert!(!d.doc.get_dictionary(desc).unwrap().has(b"CharSet"));
    assert!(lists_reported(&d).is_empty());
}

#[test]
fn a_cid_keyed_cff_font_is_cut_to_the_pdfs_cids_with_each_glyph_drawn_and_measured_as_before() {
    let otf = testy_cid();
    let font = FontRef::new(&otf).unwrap();
    let src = font.table_data(Tag::new(b"CFF ")).unwrap();
    let orig = read_fonts::ps::cff::CffFontRef::new_cff(src.as_bytes(), 0, None).unwrap();
    assert!(orig.is_cid());
    // CID 7 is glyph 4 (second font DICT, local subroutine), CID 9 glyph 1, CID 12 glyph 3
    let cut = cid_cff(src.as_bytes(), &[(7, 4), (9, 1), (12, 3)]).expect("cut");
    let c = read_fonts::ps::cff::CffFontRef::new_cff(&cut, 0, None).unwrap();
    assert!(c.is_cid());
    assert_eq!(c.num_glyphs(), 4, ".notdef and the three glyphs");
    let cs = c.charset().unwrap();
    let advance = |f: &read_fonts::ps::cff::CffFontRef, g: GlyphId| {
        let sf = f.subfont(f.subfont_index(g).unwrap(), &[]).unwrap();
        f.advance(&sf, g, &[], None).unwrap().unwrap()
    };
    for (cid, old) in [(7u16, 4u32), (9, 1), (12, 3)] {
        let g = cs.glyph_id(read_fonts::ps::Sid::new(cid)).unwrap_or_else(|| panic!("CID {cid} missing"));
        assert_eq!(c.charstrings().get(g.to_u32() as usize).unwrap(), orig.charstrings().get(old as usize).unwrap(), "CID {cid}");
        assert_eq!(advance(&c, g), advance(&orig, GlyphId::new(old)), "CID {cid} keeps its width (its font DICT came with it)");
    }
    assert_eq!(advance(&orig, GlyphId::new(4)), 667.0, "the second font DICT's nominalWidthX counts");
}

#[test]
fn a_cid_font_gets_a_cid_keyed_postscript_font_under_its_own_cids() {
    let fonts = Fonts::new(&[("TestyCID.otf", testy_cid())]);
    let faces = fonts.faces();
    let mut f = japanese("UniJIS-UCS2-H", "CIDFontType0");
    if let Ok(Object::Array(df)) = f.get_mut(b"DescendantFonts") {
        if let Some(Object::Dictionary(c)) = df.first_mut() {
            c.set("DW", Object::Integer(667));
        }
    }
    let mut d = pdf(f, &[0x00, 0x41, 0x00, 0x42], None, false);
    let needs = needs(&d);
    let s = suggest(&needs[0], &faces, "", 5);
    assert_eq!(s.len(), 1, "the CID-keyed face is offered for a Type 0 font");
    assert!(s[0].1.exact(), "{}", s[0].1.words(&needs[0]));
    let (ca, cb) = (needs[0].wants[&0x41].cid.unwrap(), needs[0].wants[&0x42].cid.unwrap());
    let choices: Choices = [(needs[0].id, Some(s[0].0))].into_iter().collect();
    let msg = embed(&mut d, &choices, &faces);
    assert_eq!(msg, "1 font embedded: Hack-Regular as Testy Regular.");
    let fd = font_of(&d);
    let cid = descendant(&d.doc, &fd).unwrap();
    assert_eq!(get_name(&d.doc, &cid, b"Subtype").as_deref(), Some("CIDFontType0"));
    assert!(cid.get(b"CIDToGIDMap").is_err(), "a CID font of PostScript outlines has no CIDToGIDMap");
    let desc = get_dict(&d.doc, &cid, b"FontDescriptor").unwrap().clone();
    let Some(Object::Stream(st)) = get(&d.doc, &desc, b"FontFile3") else { panic!("no FontFile3") };
    assert_eq!(get_name(&d.doc, &st.dict, b"Subtype").as_deref(), Some("CIDFontType0C"));
    let prog = st.decompressed_content().unwrap();
    let c = read_fonts::ps::cff::CffFontRef::new_cff(&prog, 0, None).unwrap();
    let orig_otf = testy_cid();
    let of = FontRef::new(&orig_otf).unwrap();
    let orig = read_fonts::ps::cff::CffFontRef::new_cff(of.table_data(Tag::new(b"CFF ")).unwrap().as_bytes(), 0, None).unwrap();
    // A is the face's glyph 1, B its glyph 4, now under the PDF's Adobe-Japan1 CIDs
    for (cid, old) in [(ca, 1usize), (cb, 4)] {
        let g = c.charset().unwrap().glyph_id(read_fonts::ps::Sid::new(cid as u16)).unwrap();
        assert_eq!(c.charstrings().get(g.to_u32() as usize).unwrap(), orig.charstrings().get(old).unwrap());
    }
    assert_eq!(not_embedded(&d), 0);
    assert!(widths_reported(&d).is_empty(), "{:?}", widths_reported(&d));
}
