//! Embed Fonts. A font the PDF uses without carrying it gets the font itself, found among the
//! fonts installed on this computer by the name the PDF gives it, or a replacement the user
//! picks. The font is cut down to the glyphs the PDF can show (glyph numbers kept), and the
//! widths the PDF lays its text out with stay as they are. Written from the PDF specification
//! (ISO 32000-1, 9.6-9.9), the OpenType specification and Adobe's CFF and Type 2 charstring notes.

use crate::content::font_info;
use crate::model::PdfDoc;
use crate::util::*;
use lopdf::content::Content;
use lopdf::{Dictionary, Object, ObjectId, Stream};
use read_fonts::types::{GlyphId, Tag};
use read_fonts::{FontRef, TableProvider};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// ---------------------------------------------------------------------------------------------
// The fonts installed on this computer

/// One font face in an installed font file (a collection holds several).
#[derive(Clone, Debug)]
pub struct Face {
    pub path: PathBuf,
    pub index: u32,
    /// PostScript name, and the full name people know it by.
    pub ps: String,
    pub full: String,
    pub bold: bool,
    pub italic: bool,
    /// OS/2 fsType: what the font's licence allows embedding for.
    pub fs_type: u16,
    /// Has Basic Latin letters.
    pub latin: bool,
    /// Its outlines are CFF (PostScript) rather than TrueType.
    pub cff: bool,
    keys: Vec<String>,
}

impl Face {
    /// Why the font's licence doesn't allow embedding it, if it doesn't.
    pub fn not_allowed(&self) -> Option<&'static str> {
        if self.fs_type & 0x000F == 0x0002 {
            Some("its licence doesn't allow embedding")
        } else if self.fs_type & 0x0200 != 0 {
            Some("its licence allows embedding only as pictures")
        } else {
            None
        }
    }

    pub fn label(&self) -> String {
        if self.full.is_empty() { self.ps.clone() } else { self.full.clone() }
    }

    fn matches(&self, k: &str) -> bool {
        self.keys.iter().any(|x| x == k)
    }
}

/// A font name compared the way font names are: no subset prefix ("ABCDEF+"), no spaces,
/// hyphens or commas, any case ("Arial,Bold" = "Arial Bold" = "arial-bold").
pub fn key(name: &str) -> String {
    strip_subset(name).chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn strip_subset(name: &str) -> &str {
    let b = name.as_bytes();
    if b.len() > 7 && b[6] == b'+' && b[..6].iter().all(|c| c.is_ascii_uppercase()) { &name[7..] } else { name }
}

/// Where this system keeps fonts: the shared and the user's own folders. TAGCRAFT_FONT_DIRS
/// (separated like PATH) adds more.
pub fn font_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if cfg!(windows) {
        let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        v.push(win.join("Fonts"));
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(l).join("Microsoft").join("Windows").join("Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        v.push("/System/Library/Fonts".into());
        v.push("/Library/Fonts".into());
        if let Some(h) = &home {
            v.push(h.join("Library/Fonts"));
        }
    } else {
        let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
        for d in data.split(':').filter(|d| !d.is_empty()) {
            v.push(Path::new(d).join("fonts"));
        }
        let user_data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".local/share")));
        if let Some(u) = user_data {
            v.push(u.join("fonts"));
        }
        if let Some(h) = &home {
            v.push(h.join(".fonts"));
        }
    }
    if let Some(extra) = std::env::var_os("TAGCRAFT_FONT_DIRS") {
        v.extend(std::env::split_paths(&extra));
    }
    let mut seen = HashSet::new();
    v.retain(|p| seen.insert(p.clone()));
    v
}

/// The installed fonts, read once.
pub fn installed() -> &'static [Face] {
    static FACES: OnceLock<Vec<Face>> = OnceLock::new();
    FACES.get_or_init(|| scan(&font_dirs()))
}

/// Every font face in these folders and the folders inside them.
pub fn scan(dirs: &[PathBuf]) -> Vec<Face> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut stack: Vec<(PathBuf, usize)> = dirs.iter().map(|d| (d.clone(), 0)).collect();
    let mut files = vec![];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(canon) = dir.canonicalize() else { continue };
        if !seen.insert(canon) || depth > 8 {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push((p, depth + 1));
            } else if p.extension().and_then(|x| x.to_str()).map(|x| matches!(x.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc")).unwrap_or(false) {
                files.push(p);
            }
        }
    }
    files.sort();
    let mut seen_files = HashSet::new();
    for p in files {
        if let Ok(c) = p.canonicalize() {
            if !seen_files.insert(c) {
                continue;
            }
        }
        out.extend(read_faces(&p));
    }
    out
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    b.get(i..i + 2).map(|x| u16::from_be_bytes([x[0], x[1]])).unwrap_or(0)
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).unwrap_or(0)
}

/// The faces of one font file, reading only its table directory and the name and OS/2 tables.
fn read_faces(path: &Path) -> Vec<Face> {
    let Ok(mut f) = std::fs::File::open(path) else { return vec![] };
    let mut head = [0u8; 12];
    if f.read_exact(&mut head).is_err() {
        return vec![];
    }
    let offsets: Vec<u32> = if &head[..4] == b"ttcf" {
        let n = u32_at(&head, 8).min(256) as usize;
        let mut b = vec![0u8; 4 * n];
        if f.read_exact(&mut b).is_err() {
            return vec![];
        }
        (0..n).map(|i| u32_at(&b, 4 * i)).collect()
    } else {
        vec![0]
    };
    offsets.iter().enumerate().filter_map(|(i, off)| read_face(&mut f, path, *off, i as u32)).collect()
}

fn read_face(f: &mut std::fs::File, path: &Path, off: u32, index: u32) -> Option<Face> {
    let mut read = |at: u64, len: usize| -> Option<Vec<u8>> {
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut b = vec![0u8; len];
        f.read_exact(&mut b).ok()?;
        Some(b)
    };
    let hdr = read(off as u64, 12)?;
    if !matches!(&hdr[..4], [0, 1, 0, 0] | b"OTTO" | b"true") {
        return None;
    }
    let n = u16_at(&hdr, 4) as usize;
    let dir = read(off as u64 + 12, 16 * n)?;
    let mut tables: HashMap<[u8; 4], (u32, u32)> = HashMap::new();
    for i in 0..n {
        let r = &dir[16 * i..16 * i + 16];
        tables.insert([r[0], r[1], r[2], r[3]], (u32_at(r, 8), u32_at(r, 12)));
    }
    let cff = tables.contains_key(b"CFF ");
    if !cff && !tables.contains_key(b"glyf") {
        return None;
    }
    let (no, nl) = *tables.get(b"name")?;
    let names = read_names(&read(no as u64, (nl as usize).min(1 << 20))?);
    let os2 = tables.get(b"OS/2").and_then(|(o, l)| read(*o as u64, (*l as usize).min(100)));
    let get = |id: u16| names.get(&id).cloned().unwrap_or_default();
    let ps = get(6);
    let full = get(4);
    let (fam, sub, tfam, tsub) = (get(1), get(2), get(16), get(17));
    let style_text = format!("{sub} {tsub} {full}").to_lowercase();
    let (bold, italic, fs_type, latin) = match &os2 {
        Some(o) if o.len() >= 64 => {
            let sel = u16_at(o, 62);
            let weight = u16_at(o, 4);
            (sel & 0x20 != 0 || weight >= 600, sel & 0x201 != 0, u16_at(o, 8), u32_at(o, 42) & 1 != 0 || u32_at(o, 42) == 0)
        }
        _ => (style_text.contains("bold"), style_text.contains("italic") || style_text.contains("oblique"), 0, true),
    };
    if ps.is_empty() && full.is_empty() {
        return None;
    }
    let mut keys = vec![key(&ps), key(&full), key(&format!("{fam}{sub}")), key(&format!("{tfam}{tsub}"))];
    let plain = |s: &str| matches!(s.to_lowercase().as_str(), "regular" | "roman" | "normal" | "book" | "");
    if plain(&sub) {
        keys.push(key(&fam));
    }
    if !tfam.is_empty() && plain(&tsub) {
        keys.push(key(&tfam));
    }
    keys.retain(|k| !k.is_empty());
    keys.dedup();
    Some(Face { path: path.to_path_buf(), index, ps, full, bold, italic, fs_type, latin, cff, keys })
}

/// The name table's strings by name ID, English (Windows) first.
fn read_names(b: &[u8]) -> HashMap<u16, String> {
    let count = u16_at(b, 2) as usize;
    let so = u16_at(b, 4) as usize;
    let mut best: HashMap<u16, (u8, String)> = HashMap::new();
    for i in 0..count {
        let r = 6 + 12 * i;
        let (pid, lid, nid, len, o) = (u16_at(b, r), u16_at(b, r + 4), u16_at(b, r + 6), u16_at(b, r + 8) as usize, u16_at(b, r + 10) as usize);
        let rank = match (pid, lid) {
            (3, 0x409) => 3,
            (3, _) | (0, _) => 2,
            (1, 0) => 1,
            _ => continue,
        };
        let Some(s) = b.get(so + o..so + o + len) else { continue };
        let text = if pid == 1 {
            s.iter().map(|c| *c as char).collect()
        } else {
            String::from_utf16_lossy(&s.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())
        };
        if best.get(&nid).map(|x| x.0 < rank).unwrap_or(true) {
            best.insert(nid, (rank, text.trim().to_string()));
        }
    }
    best.into_iter().map(|(k, v)| (k, v.1)).collect()
}

/// The installed face the PDF's font name names, if there is one.
pub fn find(faces: &[Face], pdf_name: &str) -> Option<usize> {
    let k = key(pdf_name);
    let hits: Vec<usize> = (0..faces.len()).filter(|i| faces[*i].matches(&k)).collect();
    hits.iter().copied().find(|i| faces[*i].not_allowed().is_none()).or(hits.first().copied())
}

// ---------------------------------------------------------------------------------------------
// The fonts the PDF needs

/// What a font is in the PDF.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Type 1 or TrueType, one byte a character.
    Simple { symbolic: bool },
    /// Type 0 with Identity-H or Identity-V: two-byte codes that are glyph numbers.
    Identity,
}

/// One character code the font has to show.
#[derive(Clone, Debug)]
pub struct Want {
    /// The glyph name the PDF's encoding gives the code (simple fonts that aren't symbolic).
    pub name: Option<String>,
    /// The text it reads as, from the font's ToUnicode or the glyph name.
    pub ch: Option<char>,
    /// The width the PDF lays it out with (1/1000 em).
    pub width: Option<f64>,
}

/// A font the PDF uses without carrying it.
#[derive(Clone, Debug)]
pub struct Need {
    pub id: ObjectId,
    /// The name the PDF gives it (BaseFont), as written.
    pub name: String,
    pub kind: Kind,
    pub wants: BTreeMap<u32, Want>,
    /// Codes the pages and forms show.
    pub used: BTreeSet<u32>,
    pub bold: bool,
    pub italic: bool,
    pub serif: bool,
    pub fixed: bool,
    /// Typing into form fields uses it: embed all of it, so new text has its letters.
    pub whole: bool,
    /// Why TagCraft can't embed this font, if it can't.
    pub problem: Option<String>,
}

impl Need {
    pub fn plain_name(&self) -> &str {
        strip_subset(&self.name)
    }
}

fn mac_roman(c: u32) -> Option<char> {
    const HI: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{F8FF}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
    match c {
        0x20..=0x7E => char::from_u32(c),
        0x80..=0xFF => HI.chars().nth((c - 0x80) as usize),
        _ => None,
    }
}

fn char_name(ch: char) -> Option<String> {
    let mut buf = [0u8; 64];
    read_fonts::ps::agl::char_to_name(ch, &mut buf).map(|s| s.to_string())
}

fn name_char(n: &str) -> Option<char> {
    read_fonts::ps::agl::name_to_char(n)
}

/// The glyph name each code of a simple font stands for: its base encoding, then Differences.
fn encoding_names(doc: &lopdf::Document, fd: &Dictionary, truetype: bool) -> Vec<Option<String>> {
    let base_name = match get(doc, fd, b"Encoding") {
        Some(Object::Name(n)) => Some(String::from_utf8_lossy(n).into_owned()),
        Some(Object::Dictionary(e)) => get_name(doc, e, b"BaseEncoding"),
        _ => None,
    };
    let from = |t: &[&str; 256]| -> Vec<Option<String>> { t.iter().map(|s| (!s.is_empty()).then(|| s.to_string())).collect() };
    let mut names: Vec<Option<String>> = match base_name.as_deref() {
        Some("WinAnsiEncoding") => from(&crate::std14::WIN_ANSI),
        Some("MacRomanEncoding") => (0..256).map(|c| mac_roman(c).and_then(char_name)).collect(),
        Some("StandardEncoding") => from(&crate::std14::STANDARD),
        _ if truetype => from(&crate::std14::WIN_ANSI),
        _ => from(&crate::std14::STANDARD),
    };
    if let Some(Object::Dictionary(e)) = get(doc, fd, b"Encoding") {
        if let Some(Object::Array(diff)) = get(doc, e, b"Differences") {
            let mut code = 0usize;
            for o in diff {
                match deref(doc, o) {
                    Object::Integer(i) => code = *i as usize,
                    Object::Name(n) => {
                        if code < 256 {
                            names[code] = Some(String::from_utf8_lossy(n).into_owned());
                        }
                        code += 1;
                    }
                    _ => {}
                }
            }
        }
    }
    names
}

fn descriptor_of(doc: &lopdf::Document, fd: &Dictionary) -> Option<Dictionary> {
    if get_name(doc, fd, b"Subtype").as_deref() == Some("Type0") {
        let cid = descendant(doc, fd)?;
        get_dict(doc, &cid, b"FontDescriptor").cloned()
    } else {
        get_dict(doc, fd, b"FontDescriptor").cloned()
    }
}

fn descendant(doc: &lopdf::Document, fd: &Dictionary) -> Option<Dictionary> {
    let df = get(doc, fd, b"DescendantFonts").map(|o| as_list(doc, o)).unwrap_or_default();
    match df.first().map(|o| deref(doc, o)) {
        Some(Object::Dictionary(c)) => Some(c.clone()),
        _ => None,
    }
}

fn is_embedded(doc: &lopdf::Document, fd: &Dictionary) -> bool {
    descriptor_of(doc, fd).map(|x| x.has(b"FontFile") || x.has(b"FontFile2") || x.has(b"FontFile3")).unwrap_or(false)
}

/// Every font the content selects, with the character codes it shows: on the pages, in the
/// forms they paint (which take the page's fonts when they have none of their own), and in
/// every other form XObject (annotation appearances among them).
pub(crate) fn used_codes(d: &PdfDoc) -> HashMap<ObjectId, BTreeSet<u32>> {
    fn run(doc: &lopdf::Document, data: &[u8], res: &Dictionary, out: &mut HashMap<ObjectId, BTreeSet<u32>>, depth: usize) {
        let Ok(c) = Content::decode(data) else { return };
        let fonts = get_dict(doc, res, b"Font");
        let mut cur: Option<(ObjectId, bool)> = None;
        let mut stack = vec![];
        for op in &c.operations {
            match op.operator.as_str() {
                "q" => stack.push(cur),
                "Q" => cur = stack.pop().unwrap_or(None),
                "Tf" => {
                    cur = op.operands.first().and_then(|n| if let Object::Name(n) = n { Some(n) } else { None }).and_then(|n| fonts.and_then(|f| f.get(n).ok())).and_then(|o| if let Object::Reference(r) = o { Some(*r) } else { None }).map(|id| {
                        let two = doc.get_dictionary(id).ok().map(|x| get_name(doc, x, b"Subtype").as_deref() == Some("Type0")).unwrap_or(false);
                        (id, two)
                    });
                    if let Some((id, _)) = cur {
                        out.entry(id).or_default();
                    }
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    let Some((id, two)) = cur else { continue };
                    let set = out.entry(id).or_default();
                    let mut add = |b: &Vec<u8>| {
                        if two {
                            for p in b.chunks(2).filter(|p| p.len() == 2) {
                                set.insert(u16::from_be_bytes([p[0], p[1]]) as u32);
                            }
                        } else {
                            set.extend(b.iter().map(|c| *c as u32));
                        }
                    };
                    for o in &op.operands {
                        match o {
                            Object::String(b, _) => add(b),
                            Object::Array(a) => a.iter().for_each(|x| if let Object::String(b, _) = x { add(b) }),
                            _ => {}
                        }
                    }
                }
                "Do" if depth < 6 => {
                    let n = op.operands.first().and_then(|n| if let Object::Name(n) = n { Some(n) } else { None });
                    if let Some(Object::Stream(s)) = n.and_then(|n| get_dict(doc, res, b"XObject").and_then(|x| x.get(n).ok())).map(|v| deref(doc, v)) {
                        if get_name(doc, &s.dict, b"Subtype").as_deref() == Some("Form") {
                            let fres = get_dict(doc, &s.dict, b"Resources").cloned().unwrap_or_else(|| res.clone());
                            let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                            run(doc, &data, &fres, out, depth + 1);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let doc = &d.doc;
    let mut out: HashMap<ObjectId, BTreeSet<u32>> = HashMap::new();
    for pg in &d.pages {
        let res = crate::content::page_resources(doc, *pg);
        run(doc, &doc.get_page_content(*pg), &res, &mut out, 0);
    }
    for o in doc.objects.values() {
        let Object::Stream(s) = o else { continue };
        if get_name(doc, &s.dict, b"Subtype").as_deref() != Some("Form") {
            continue;
        }
        if let Some(res) = get_dict(doc, &s.dict, b"Resources") {
            let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
            run(doc, &data, res, &mut out, 6);
        }
    }
    out
}

/// Fonts that form fields type with: the AcroForm's default resources.
fn field_fonts(d: &PdfDoc) -> HashSet<ObjectId> {
    let doc = &d.doc;
    let mut v = HashSet::new();
    let Some(cat) = doc.catalog().ok() else { return v };
    if let Some(af) = get_dict(doc, cat, b"AcroForm") {
        if let Some(f) = get_dict(doc, af, b"DR").and_then(|dr| get_dict(doc, dr, b"Font")) {
            for (_, o) in f.iter() {
                if let Object::Reference(r) = o {
                    v.insert(*r);
                }
            }
        }
    }
    v
}

/// The fonts the PDF uses without carrying them, with what each has to show.
pub fn needs(d: &PdfDoc) -> Vec<Need> {
    let doc = &d.doc;
    let used = used_codes(d);
    let fields = field_fonts(d);
    let mut out = vec![];
    for (id, o) in &doc.objects {
        let Object::Dictionary(fd) = o else { continue };
        if get_name(doc, fd, b"Type").as_deref() != Some("Font") {
            continue;
        }
        let sub = get_name(doc, fd, b"Subtype").unwrap_or_default();
        if !matches!(sub.as_str(), "Type1" | "MMType1" | "TrueType" | "Type0") || is_embedded(doc, fd) {
            continue;
        }
        if !used.contains_key(id) && !fields.contains(id) {
            continue;
        }
        let codes = used.get(id).cloned().unwrap_or_default();
        let name = get_name(doc, fd, b"BaseFont").unwrap_or_else(|| "(unnamed)".into());
        let desc = descriptor_of(doc, fd);
        let flags = desc.as_ref().and_then(|x| get_int(doc, x, b"Flags")).unwrap_or(0);
        let fi = font_info(doc, fd);
        let lower = key(&name);
        let std = std14_symbolic(&lower);
        let mut problem = None;
        let mut wants = BTreeMap::new();
        let kind = if sub == "Type0" {
            let enc = get_name(doc, fd, b"Encoding").unwrap_or_default();
            let cid_sub = descendant(doc, fd).and_then(|c| get_name(doc, &c, b"Subtype")).unwrap_or_default();
            if !matches!(enc.as_str(), "Identity-H" | "Identity-V") {
                problem = Some(format!("it's a CID font with the {} character map, which TagCraft can't match to an installed font", if enc.is_empty() { "embedded".to_string() } else { enc }));
            } else if cid_sub != "CIDFontType2" {
                problem = Some("it's a CID font of PostScript outlines numbered by character ID, which TagCraft can't match to an installed font".into());
            }
            for c in &codes {
                let ch = fi.to_unicode.get(c).and_then(|t| { let mut it = t.chars(); let f = it.next(); if it.next().is_none() { f } else { None } });
                wants.insert(*c, Want { name: None, ch, width: Some(fi.widths.get(c).copied().unwrap_or(fi.default_w)) });
            }
            Kind::Identity
        } else {
            let truetype = sub == "TrueType";
            let symbolic = std || (flags & 4 != 0 && flags & 32 == 0 && !fd.has(b"Encoding")) || (truetype && !fd.has(b"Encoding") && flags & 32 == 0);
            if symbolic {
                let mut codes_all: BTreeSet<u32> = codes.clone();
                codes_all.extend(fi.widths.keys().copied().filter(|c| *c < 256));
                for c in codes_all {
                    wants.insert(c, Want { name: None, ch: None, width: fi.widths.get(&c).copied() });
                }
            } else {
                let names = encoding_names(doc, fd, truetype);
                for (c, n) in names.into_iter().enumerate() {
                    let c = c as u32;
                    let Some(n) = n else { continue };
                    if n == ".notdef" {
                        continue;
                    }
                    let ch = fi.to_unicode.get(&c).and_then(|t| { let mut it = t.chars(); let f = it.next(); if it.next().is_none() { f } else { None } }).or_else(|| name_char(&n));
                    wants.insert(c, Want { name: Some(n), ch, width: fi.widths.get(&c).copied() });
                }
            }
            Kind::Simple { symbolic }
        };
        let base_l = strip_subset(&name).to_lowercase();
        out.push(Need {
            id: *id,
            name: name.clone(),
            kind,
            wants,
            used: codes,
            bold: fi.bold,
            italic: flags & 64 != 0 || base_l.contains("italic") || base_l.contains("oblique"),
            serif: flags & 2 != 0 || base_l.starts_with("times") || base_l.contains("serif") && !base_l.contains("sans"),
            fixed: flags & 1 != 0 || base_l.starts_with("courier"),
            whole: fields.contains(id),
            problem,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    out
}

fn std14_symbolic(k: &str) -> bool {
    k == "symbol" || k == "zapfdingbats"
}

// ---------------------------------------------------------------------------------------------
// How well a font fits

/// How an installed face fits a font the PDF needs.
#[derive(Clone, Debug, Default)]
pub struct Fit {
    /// Code -> glyph number, for every code the face has a glyph for.
    pub gids: BTreeMap<u32, u16>,
    /// Glyph names to write in the encoding (CFF faces name their glyphs; the PDF must use them).
    pub names: BTreeMap<u32, String>,
    /// Codes the pages show that the face has no glyph for.
    pub missing: Vec<u32>,
    /// Codes the pages show whose width in the face differs from the PDF's: code, PDF, face.
    pub differ: Vec<(u32, f64, f64)>,
    /// A Type 0 font's glyph numbers didn't match the text: another version of the font.
    pub wrong_version: bool,
    /// Codes the font could show (used or not) whose widths differ, and by how much in all:
    /// how close the face is to the font beyond the characters this PDF happens to use.
    pub differ_all: usize,
    pub off_all: i64,
}

impl Fit {
    pub fn exact(&self) -> bool {
        self.missing.is_empty() && self.differ.is_empty() && !self.wrong_version
    }

    /// For sorting: fewest missing, then fewest widths off, then smallest difference.
    fn score(&self) -> (bool, usize, usize, usize) {
        (self.wrong_version, self.missing.len(), self.differ.len(), self.differ_all)
    }

    /// In words, for the list of fonts.
    pub fn words(&self, need: &Need) -> String {
        let n = need.used.len();
        if self.wrong_version {
            return "a different version of the font: its glyphs don't match the text".into();
        }
        let mut parts = vec![];
        if !self.missing.is_empty() {
            parts.push(format!("has no glyph for {} of the {n} characters used", self.missing.len()));
        }
        if !self.differ.is_empty() {
            parts.push(format!("{} of the {n} characters used are a different width", self.differ.len()));
        }
        if parts.is_empty() { format!("widths match all {n} characters used") } else { parts.join("; ") }
    }
}

/// A face's file, read and parsed.
pub struct Loaded {
    pub data: Vec<u8>,
    pub index: u32,
}

impl Loaded {
    pub fn open(face: &Face) -> Option<Loaded> {
        let data = std::fs::read(&face.path).ok()?;
        FontRef::from_index(&data, face.index).ok()?;
        Some(Loaded { data, index: face.index })
    }

    /// Only the tables that say which glyph each character is and how wide: enough to see how
    /// a face fits, read quickly (and kept) for the list of fonts that could stand in.
    pub fn light(face: &Face) -> Option<std::sync::Arc<Loaded>> {
        static CACHE: OnceLock<std::sync::Mutex<HashMap<(PathBuf, u32), Option<std::sync::Arc<Loaded>>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(Default::default);
        let k = (face.path.clone(), face.index);
        if let Some(v) = cache.lock().ok()?.get(&k) {
            return v.clone();
        }
        let v = Self::read_light(face).map(std::sync::Arc::new);
        cache.lock().ok()?.insert(k, v.clone());
        v
    }

    fn read_light(face: &Face) -> Option<Loaded> {
        let mut f = std::fs::File::open(&face.path).ok()?;
        let mut read = |at: u64, len: usize| -> Option<Vec<u8>> {
            f.seek(SeekFrom::Start(at)).ok()?;
            let mut b = vec![0u8; len];
            f.read_exact(&mut b).ok()?;
            Some(b)
        };
        let first = read(0, 12)?;
        let off = if &first[..4] == b"ttcf" { u32_at(&read(12 + 4 * face.index as u64, 4)?, 0) as u64 } else { 0 };
        let hdr = read(off, 12)?;
        let n = u16_at(&hdr, 4) as usize;
        let dir = read(off + 12, 16 * n)?;
        let mut tables = vec![];
        for i in 0..n {
            let r = &dir[16 * i..16 * i + 16];
            let tag = [r[0], r[1], r[2], r[3]];
            let (o, l) = (u32_at(r, 8) as u64, u32_at(r, 12) as usize);
            if &tag == b"CFF " && l >= (2 << 20) {
                return None; // a large CID-keyed font (Chinese, Japanese, Korean): can't be a simple font
            }
            let want = matches!(&tag, b"head" | b"hhea" | b"hmtx" | b"maxp" | b"cmap" | b"OS/2") || (&tag == b"post" && !face.cff) || &tag == b"CFF ";
            if want {
                tables.push((tag, read(o, l)?));
            }
        }
        let data = build_sfnt(u32_at(&hdr, 0), tables);
        let font = FontRef::new(&data).ok()?;
        if face.cff {
            // only name-keyed CFF fonts can be embedded for a simple font
            let cff = font.table_data(Tag::new(b"CFF "))?;
            if read_fonts::ps::cff::CffFontRef::new_cff(cff.as_bytes(), 0, None).ok()?.is_cid() {
                return None;
            }
        }
        Some(Loaded { data, index: 0 })
    }

    pub fn font(&self) -> FontRef<'_> {
        FontRef::from_index(&self.data, self.index).expect("checked in open")
    }
}

/// A face's character map subtable for these (platform, encoding) pairs, first found first.
fn subtable<'a>(font: &FontRef<'a>, pairs: &[(u16, Option<u16>)]) -> Option<read_fonts::tables::cmap::CmapSubtable<'a>> {
    let cmap = font.cmap().ok()?;
    for (p, e) in pairs {
        for r in cmap.encoding_records() {
            if r.platform_id() as u16 == *p && e.map(|e| e == r.encoding_id()).unwrap_or(true) {
                if let Ok(s) = r.subtable(cmap.offset_data()) {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn lookup(s: &Option<read_fonts::tables::cmap::CmapSubtable>, code: u32) -> Option<u16> {
    s.as_ref()?.map_codepoint(code).map(|g| g.to_u32() as u16).filter(|g| *g != 0)
}

/// Glyph names of a CFF face, both ways.
fn cff_names(font: &FontRef) -> Option<(HashMap<String, u16>, HashMap<u16, String>)> {
    let data = font.table_data(Tag::new(b"CFF "))?;
    let cff = read_fonts::ps::cff::CffFontRef::new_cff(data.as_bytes(), 0, None).ok()?;
    let cs = cff.charset()?;
    let mut by_name = HashMap::new();
    let mut by_gid = HashMap::new();
    for (g, sid) in cs.iter() {
        if let Some(s) = cff.string(sid) {
            let n = String::from_utf8_lossy(s).into_owned();
            by_name.insert(n.clone(), g.to_u32() as u16);
            by_gid.insert(g.to_u32() as u16, n);
        }
    }
    Some((by_name, by_gid))
}

fn post_names(font: &FontRef) -> HashMap<String, u16> {
    let mut m = HashMap::new();
    if let Ok(p) = font.post() {
        let n = font.maxp().map(|m| m.num_glyphs()).unwrap_or(0);
        for g in 0..n {
            if let Some(name) = p.glyph_name(read_fonts::types::GlyphId16::new(g)) {
                m.entry(name.to_string()).or_insert(g);
            }
        }
    }
    m
}

fn cff_builtin(font: &FontRef, code: u32) -> Option<u16> {
    let data = font.table_data(Tag::new(b"CFF "))?;
    let cff = read_fonts::ps::cff::CffFontRef::new_cff(data.as_bytes(), 0, None).ok()?;
    // a symbol font has its own built-in encoding; a standard one would give letters
    let enc = cff.encoding().filter(|e| e.predefined().is_none())?;
    enc.map(code as u8).map(|g| g.to_u32() as u16).filter(|g| *g != 0)
}

/// How this face fits the font: a glyph for each code, and how the widths compare.
pub fn fit(need: &Need, face: &Face, l: &Loaded) -> Fit {
    fit_with(need, face, l, false)
}

/// `names`: also find each glyph's name in a CFF face, and look glyphs up by name first (what
/// embedding needs; seeing how a face fits doesn't).
fn fit_with(need: &Need, face: &Face, l: &Loaded, names: bool) -> Fit {
    let font = l.font();
    let upem = font.head().map(|h| h.units_per_em()).unwrap_or(1000).max(1) as f64;
    let hmtx = font.hmtx().ok();
    let nglyphs = font.maxp().map(|m| m.num_glyphs()).unwrap_or(0) as u32;
    // a CFF font is embedded as its bare CFF program, whose widths are its charstrings'
    let cff_data = if face.cff { font.table_data(Tag::new(b"CFF ")) } else { None };
    let cff_font = cff_data.as_ref().and_then(|d| read_fonts::ps::cff::CffFontRef::new_cff(d.as_bytes(), 0, None).ok());
    let advance = |g: u16| -> Option<f64> {
        let gid = GlyphId::new(g as u32);
        match &cff_font {
            Some(c) => {
                let sf = c.subfont(c.subfont_index(gid)?, &[]).ok()?;
                c.advance(&sf, gid, &[], None).ok().flatten().map(|a| a as f64 * 1000.0 / c.upem().max(1) as f64)
            }
            None => hmtx.as_ref().and_then(|h| h.advance(gid)).map(|a| a as f64 * 1000.0 / upem),
        }
    };
    let mut f = Fit::default();
    let uni = subtable(&font, &[(3, Some(10)), (3, Some(1)), (0, None)]);
    let sym = if matches!(need.kind, Kind::Simple { symbolic: true }) && !face.cff { (subtable(&font, &[(3, Some(0))]), subtable(&font, &[(1, Some(0))])) } else { (None, None) };
    let mut by_name: Option<HashMap<String, u16>> = None;
    let cff = if names && face.cff { cff_names(&font) } else { None };
    let mut name_gid = |n: &str| -> Option<u16> {
        if let Some((m, _)) = &cff {
            return m.get(n).copied().filter(|g| *g != 0);
        }
        let m = by_name.get_or_insert_with(|| if face.cff { cff_names(&font).map(|x| x.0).unwrap_or_default() } else { post_names(&font) });
        m.get(n).copied().filter(|g| *g != 0)
    };
    let mut matched = 0;
    let mut checked = 0;
    for (code, w) in &need.wants {
        let g = match need.kind {
            Kind::Identity => {
                let g = *code;
                if let Some(ch) = w.ch {
                    if need.used.contains(code) {
                        checked += 1;
                        if lookup(&uni, ch as u32) == Some(g as u16) {
                            matched += 1;
                        }
                    }
                }
                (g < nglyphs).then_some(g as u16)
            }
            Kind::Simple { symbolic: true } => {
                if face.cff {
                    cff_builtin(&font, *code)
                } else {
                    lookup(&sym.0, 0xF000 + code).or_else(|| lookup(&sym.0, *code)).or_else(|| if uni.is_none() { lookup(&sym.1, *code) } else { None })
                }
            }
            Kind::Simple { symbolic: false } => {
                if cff.is_some() {
                    w.name.as_deref().and_then(&mut name_gid).or_else(|| w.ch.and_then(|c| lookup(&uni, c as u32)))
                } else {
                    // by name only when embedding, or when the name stands for no character:
                    // building a face's names takes time the list of fonts can't spend
                    w.ch.and_then(|c| lookup(&uni, c as u32)).or_else(|| w.name.as_deref().filter(|_| names || w.ch.is_none()).and_then(&mut name_gid))
                }
            }
        };
        let Some(g) = g else {
            if need.used.contains(code) {
                f.missing.push(*code);
            }
            continue;
        };
        f.gids.insert(*code, g);
        if let Some((_, by_gid)) = &cff {
            if let Some(n) = by_gid.get(&g) {
                f.names.insert(*code, n.clone());
            }
        }
        if let (Some(pw), Some(fw)) = (w.width, advance(g)) {
            if (pw - fw).abs() > 1.0 {
                f.differ_all += 1;
                f.off_all += (pw - fw).abs().round() as i64;
                if need.used.contains(code) {
                    f.differ.push((*code, pw, fw));
                }
            }
        }
    }
    if need.kind == Kind::Identity && checked > 0 && matched * 10 < checked * 9 {
        f.wrong_version = true;
    }
    f
}

/// Installed faces that could stand in for the font, best fit first: the same style, with
/// Latin letters (unless the font is symbolic), allowed to be embedded. `filter` narrows them
/// to names containing it.
pub fn suggest(need: &Need, faces: &[Face], filter: &str, limit: usize) -> Vec<(usize, Fit)> {
    let fk = key(filter);
    let symbolic = matches!(need.kind, Kind::Simple { symbolic: true });
    // a first look at a dozen characters, then the closest faces in full
    let mut probe = need.clone();
    let pick: BTreeSet<u32> = need.used.iter().filter(|c| need.wants.get(c).map(|w| w.width.is_some()).unwrap_or(false)).copied().step_by((need.used.len() / 12).max(1)).take(12).collect();
    let pick = if pick.is_empty() { need.wants.keys().copied().step_by((need.wants.len() / 12).max(1)).take(12).collect() } else { pick };
    probe.wants.retain(|c, _| pick.contains(c));
    probe.used.retain(|c| pick.contains(c));
    let mut first: Vec<(usize, Fit)> = vec![];
    for (i, f) in faces.iter().enumerate() {
        if f.not_allowed().is_some() || (need.kind == Kind::Identity && f.cff) {
            continue;
        }
        if !fk.is_empty() {
            if !f.keys.iter().any(|k| k.contains(&fk)) {
                continue;
            }
        } else if f.bold != need.bold || f.italic != need.italic || (!symbolic && !f.latin) {
            continue;
        }
        let Some(l) = Loaded::light(f) else { continue };
        let fit = fit(&probe, f, &l);
        if fit.gids.is_empty() {
            continue;
        }
        first.push((i, fit));
    }
    first.sort_by(|a, b| a.1.score().cmp(&b.1.score()));
    first.truncate((limit * 3).max(30));
    let mut v: Vec<(usize, Fit)> = first.into_iter().filter_map(|(i, _)| Loaded::light(&faces[i]).map(|l| (i, fit(need, &faces[i], &l)))).collect();
    // equal fits: the name nearest the font's own (Courier New for Courier), then the closest widths
    let nk = key(need.plain_name());
    let near = |f: &Face| f.keys.iter().map(|k| k.chars().zip(nk.chars()).take_while(|(a, b)| a == b).count()).max().unwrap_or(0);
    v.sort_by(|a, b| a.1.score().cmp(&b.1.score()).then(near(&faces[b.0]).cmp(&near(&faces[a.0]))).then(a.1.off_all.cmp(&b.1.off_all)).then(faces[a.0].label().cmp(&faces[b.0].label())));
    v.truncate(limit);
    v
}

// ---------------------------------------------------------------------------------------------
// Cutting a font down: unused glyphs emptied, glyph numbers kept

fn checksum(b: &[u8]) -> u32 {
    let mut s = 0u32;
    for c in b.chunks(4) {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        s = s.wrapping_add(u32::from_be_bytes(w));
    }
    s
}

/// Writes an OpenType file from its tables.
fn build_sfnt(version: u32, mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    let n = tables.len() as u16;
    let mut pow = 1u16;
    let mut log = 0u16;
    while pow * 2 <= n {
        pow *= 2;
        log += 1;
    }
    let mut out = vec![];
    out.extend(version.to_be_bytes());
    out.extend(n.to_be_bytes());
    out.extend((pow * 16).to_be_bytes());
    out.extend(log.to_be_bytes());
    out.extend((n * 16 - pow * 16).to_be_bytes());
    let mut off = 12 + 16 * tables.len();
    let mut body = vec![];
    let mut head_at = None;
    for (tag, data) in &tables {
        out.extend(tag);
        out.extend(checksum(data).to_be_bytes());
        out.extend((off as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_at = Some(off);
        }
        body.extend(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        off = 12 + 16 * tables.len() + body.len();
    }
    out.extend(body);
    if let Some(h) = head_at {
        let adj = 0xB1B0AFBAu32.wrapping_sub(checksum(&out));
        out[h + 8..h + 12].copy_from_slice(&adj.to_be_bytes());
    }
    out
}

/// A TrueType font with every glyph but `keep` (and the glyphs they're built from) emptied.
/// `None` keeps every glyph: only the tables PDF needs are kept.
pub fn cut_truetype(font: &FontRef, keep: Option<&BTreeSet<u16>>) -> Option<Vec<u8>> {
    let tab = |t: &[u8; 4]| font.table_data(Tag::new(t)).map(|d| d.as_bytes().to_vec());
    let head = tab(b"head")?;
    let glyf = tab(b"glyf")?;
    let loca = tab(b"loca")?;
    let n = font.maxp().ok()?.num_glyphs() as usize;
    let long = u16_at(&head, 50) == 1;
    let at = |i: usize| -> usize { if long { u32_at(&loca, 4 * i) as usize } else { u16_at(&loca, 2 * i) as usize * 2 } };
    let glyph = |i: usize| -> &[u8] {
        let (a, b) = (at(i), at(i + 1));
        if i < n && a <= b && b <= glyf.len() { &glyf[a..b] } else { &[] }
    };
    let mut kept: BTreeSet<u16> = match keep {
        Some(k) => k.clone(),
        None => (0..n as u16).collect(),
    };
    kept.insert(0);
    // composite glyphs bring their parts
    let mut todo: Vec<u16> = kept.iter().copied().collect();
    while let Some(g) = todo.pop() {
        let b = glyph(g as usize);
        if b.len() < 10 || (u16_at(b, 0) as i16) >= 0 {
            continue;
        }
        let mut p = 10;
        loop {
            if p + 4 > b.len() {
                break;
            }
            let flags = u16_at(b, p);
            let part = u16_at(b, p + 2);
            if kept.insert(part) {
                todo.push(part);
            }
            p += 4 + if flags & 1 != 0 { 4 } else { 2 };
            p += if flags & 8 != 0 { 2 } else if flags & 0x40 != 0 { 4 } else if flags & 0x80 != 0 { 8 } else { 0 };
            if flags & 0x20 == 0 {
                break;
            }
        }
    }
    let mut new_glyf = vec![];
    let mut new_loca = vec![];
    for i in 0..n {
        new_loca.extend((new_glyf.len() as u32).to_be_bytes());
        if kept.contains(&(i as u16)) {
            new_glyf.extend(glyph(i));
            while new_glyf.len() % 4 != 0 {
                new_glyf.push(0);
            }
        }
    }
    new_loca.extend((new_glyf.len() as u32).to_be_bytes());
    let mut head = head;
    head[50..52].copy_from_slice(&1u16.to_be_bytes());
    head[8..12].copy_from_slice(&[0; 4]);
    let mut tables = vec![(*b"head", head), (*b"glyf", new_glyf), (*b"loca", new_loca)];
    for t in [b"cmap", b"cvt ", b"fpgm", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"prep"] {
        if let Some(d) = tab(t) {
            tables.push((*t, d));
        }
    }
    Some(build_sfnt(0x00010000, tables))
}

/// A CFF INDEX: where each item starts and ends, and where the INDEX ends.
fn cff_index(b: &[u8], at: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let count = u16_at(b, at) as usize;
    if count == 0 {
        return Some((vec![], at + 2));
    }
    let os = *b.get(at + 2)? as usize;
    if !(1..=4).contains(&os) {
        return None;
    }
    let off = |i: usize| -> Option<usize> {
        let p = at + 3 + i * os;
        let s = b.get(p..p + os)?;
        Some(s.iter().fold(0usize, |a, c| a << 8 | *c as usize))
    };
    let base = at + 3 + (count + 1) * os - 1;
    let mut v = vec![];
    for i in 0..count {
        let (a, z) = (off(i)?, off(i + 1)?);
        if z < a || base + z > b.len() {
            return None;
        }
        v.push((base + a, base + z));
    }
    Some((v, base + off(count)?))
}

fn write_index(items: &[&[u8]]) -> Vec<u8> {
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    out.push(4);
    let mut o = 1u32;
    out.extend(o.to_be_bytes());
    for i in items {
        o += i.len() as u32;
        out.extend(o.to_be_bytes());
    }
    for i in items {
        out.extend(*i);
    }
    out
}

/// A DICT's entries: operator (12 x as 1200 + x) with the raw bytes of its operands and
/// their values as integers where they are integers.
fn dict_entries(b: &[u8]) -> Vec<(u16, Vec<u8>, Vec<i64>)> {
    let mut v = vec![];
    let mut raw = vec![];
    let mut nums = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            0..=21 => {
                let op = if c == 12 { i += 1; 1200 + *b.get(i).unwrap_or(&0) as u16 } else { c as u16 };
                v.push((op, std::mem::take(&mut raw), std::mem::take(&mut nums)));
                i += 1;
                continue;
            }
            28 => {
                nums.push(i16::from_be_bytes([*b.get(i + 1).unwrap_or(&0), *b.get(i + 2).unwrap_or(&0)]) as i64);
                raw.extend(&b[i..(i + 3).min(b.len())]);
                i += 3;
            }
            29 => {
                nums.push(u32_at(b, i + 1) as i32 as i64);
                raw.extend(&b[i..(i + 5).min(b.len())]);
                i += 5;
            }
            30 => {
                let s = i;
                i += 1;
                while i < b.len() && b[i] & 0x0F != 0x0F && b[i] >> 4 != 0x0F {
                    i += 1;
                }
                i += 1;
                raw.extend(&b[s..i.min(b.len())]);
                nums.push(0);
            }
            32..=246 => {
                nums.push(c as i64 - 139);
                raw.push(c);
                i += 1;
            }
            247..=250 => {
                nums.push((c as i64 - 247) * 256 + *b.get(i + 1).unwrap_or(&0) as i64 + 108);
                raw.extend(&b[i..(i + 2).min(b.len())]);
                i += 2;
            }
            251..=254 => {
                nums.push(-(c as i64 - 251) * 256 - *b.get(i + 1).unwrap_or(&0) as i64 - 108);
                raw.extend(&b[i..(i + 2).min(b.len())]);
                i += 2;
            }
            _ => i += 1,
        }
    }
    v
}

fn int5(n: i64) -> [u8; 5] {
    let b = (n as i32).to_be_bytes();
    [29, b[0], b[1], b[2], b[3]]
}

fn subr_bias(n: usize) -> i64 {
    if n < 1240 { 107 } else if n < 33900 { 1131 } else { 32768 }
}

/// The glyphs a Type 2 charstring builds an accented letter from (endchar with four
/// arguments: the base and accent by StandardEncoding code).
fn seac_parts(cs: &[u8], gsubrs: &[&[u8]], lsubrs: &[&[u8]]) -> Option<(u8, u8)> {
    struct St<'a> {
        stack: Vec<i64>,
        stems: usize,
        gs: &'a [&'a [u8]],
        ls: &'a [&'a [u8]],
        found: Option<(u8, u8)>,
        done: bool,
        depth: usize,
    }
    fn run(s: &mut St, b: &[u8]) {
        if s.depth > 10 {
            s.done = true;
            return;
        }
        let mut i = 0;
        while i < b.len() && !s.done {
            let c = b[i];
            match c {
                28 => {
                    s.stack.push(i16::from_be_bytes([*b.get(i + 1).unwrap_or(&0), *b.get(i + 2).unwrap_or(&0)]) as i64);
                    i += 3;
                }
                32..=246 => {
                    s.stack.push(c as i64 - 139);
                    i += 1;
                }
                247..=250 => {
                    s.stack.push((c as i64 - 247) * 256 + *b.get(i + 1).unwrap_or(&0) as i64 + 108);
                    i += 2;
                }
                251..=254 => {
                    s.stack.push(-(c as i64 - 251) * 256 - *b.get(i + 1).unwrap_or(&0) as i64 - 108);
                    i += 2;
                }
                255 => {
                    s.stack.push((u32_at(b, i + 1) as i32 >> 16) as i64);
                    i += 5;
                }
                1 | 3 | 18 | 23 => {
                    s.stems += s.stack.len() / 2;
                    s.stack.clear();
                    i += 1;
                }
                19 | 20 => {
                    s.stems += s.stack.len() / 2;
                    s.stack.clear();
                    i += 1 + s.stems.div_ceil(8);
                }
                10 | 29 => {
                    let subrs = if c == 10 { s.ls } else { s.gs };
                    let n = s.stack.pop().unwrap_or(0) + subr_bias(subrs.len());
                    i += 1;
                    if let Some(sub) = usize::try_from(n).ok().and_then(|n| subrs.get(n)) {
                        s.depth += 1;
                        run(s, sub);
                        s.depth -= 1;
                    }
                }
                11 => return,
                14 => {
                    if s.stack.len() >= 4 {
                        let l = s.stack.len();
                        s.found = Some((s.stack[l - 2] as u8, s.stack[l - 1] as u8));
                    }
                    s.done = true;
                    return;
                }
                12 => {
                    s.stack.clear();
                    i += 2;
                }
                _ => {
                    s.stack.clear();
                    i += 1;
                }
            }
        }
    }
    let mut s = St { stack: vec![], stems: 0, gs: gsubrs, ls: lsubrs, found: None, done: false, depth: 0 };
    run(&mut s, cs);
    s.found
}

/// A bare CFF font (name-keyed, one font) with every charstring but `keep` (and the glyphs
/// accented letters are built from) reduced to an empty glyph. `None` keeps them all.
pub fn cut_cff(cff: &[u8], keep: Option<&BTreeSet<u16>>) -> Option<Vec<u8>> {
    let hdr = *cff.get(2)? as usize;
    let (names, a) = cff_index(cff, hdr)?;
    let (tops, a) = cff_index(cff, a)?;
    let (strings, a) = cff_index(cff, a)?;
    let (gsubrs, _) = cff_index(cff, a)?;
    let top = tops.first()?;
    let entries = dict_entries(&cff[top.0..top.1]);
    let num = |op: u16| entries.iter().find(|e| e.0 == op).map(|e| e.2.clone());
    if num(1230).is_some() {
        return None; // CID-keyed
    }
    let cs_off = *num(17)?.first()? as usize;
    let (charstrings, _) = cff_index(cff, cs_off)?;
    let n = charstrings.len();
    let charset_off = num(15).and_then(|v| v.first().copied()).unwrap_or(0) as usize;
    let enc_off = num(16).and_then(|v| v.first().copied()).unwrap_or(0) as usize;
    let private = num(18).filter(|v| v.len() == 2);
    // the private DICT and its local subroutines, copied as one block
    let (priv_block, priv_size, lsubrs): (Vec<u8>, usize, Vec<(usize, usize)>) = match &private {
        Some(p) => {
            let (size, off) = (p[0] as usize, p[1] as usize);
            let pd = cff.get(off..off + size)?;
            let subrs = dict_entries(pd).into_iter().find(|e| e.0 == 19).and_then(|e| e.2.first().copied());
            let (ls, end) = match subrs {
                Some(s) if s > 0 => cff_index(cff, off + s as usize)?,
                _ => (vec![], off + size),
            };
            (cff.get(off..end.max(off + size))?.to_vec(), size, ls)
        }
        None => (vec![], 0, vec![]),
    };
    // charset and encoding, copied
    let charset_bytes = if charset_off > 2 {
        let f = *cff.get(charset_off)?;
        let mut p = charset_off + 1;
        match f {
            0 => p += 2 * (n - 1),
            1 | 2 => {
                let mut covered = 1;
                while covered < n {
                    let left = if f == 1 { *cff.get(p + 2)? as usize } else { u16_at(cff, p + 2) as usize };
                    covered += left + 1;
                    p += if f == 1 { 3 } else { 4 };
                }
            }
            _ => return None,
        }
        Some(cff.get(charset_off..p)?.to_vec())
    } else {
        None
    };
    let enc_bytes = if enc_off > 1 {
        let f = *cff.get(enc_off)?;
        let mut p = enc_off + 1;
        match f & 0x7F {
            0 => p += 1 + *cff.get(p)? as usize,
            1 => p += 1 + 2 * *cff.get(p)? as usize,
            _ => return None,
        }
        if f & 0x80 != 0 {
            p += 1 + 3 * *cff.get(p)? as usize;
        }
        Some(cff.get(enc_off..p)?.to_vec())
    } else {
        None
    };
    // which glyphs stay
    let cs_items: Vec<&[u8]> = charstrings.iter().map(|(a, z)| &cff[*a..*z]).collect();
    let new_cs: Vec<Vec<u8>> = match keep {
        None => cs_items.iter().map(|c| c.to_vec()).collect(),
        Some(k) => {
            let mut kept: BTreeSet<u16> = k.clone();
            kept.insert(0);
            let gs: Vec<&[u8]> = gsubrs.iter().map(|(a, z)| &cff[*a..*z]).collect();
            let ls: Vec<&[u8]> = lsubrs.iter().map(|(a, z)| &cff[*a..*z]).collect();
            let font = read_fonts::ps::cff::CffFontRef::new_cff(cff, 0, None).ok()?;
            let cs = font.charset()?;
            let gid_of = |code: u8| -> Option<u16> {
                let name = crate::std14::STANDARD[code as usize];
                cs.iter().find(|(_, sid)| font.string(*sid).map(|s| s == name.as_bytes()).unwrap_or(false)).map(|(g, _)| g.to_u32() as u16)
            };
            let extra: Vec<u16> = kept.iter().filter_map(|g| cs_items.get(*g as usize)).filter_map(|c| seac_parts(c, &gs, &ls)).flat_map(|(b, a)| [gid_of(b), gid_of(a)]).flatten().collect();
            kept.extend(extra);
            cs_items.iter().enumerate().map(|(g, c)| if kept.contains(&(g as u16)) { c.to_vec() } else { vec![14] }).collect()
        }
    };
    // lay it out again: header, names, top DICT, strings, global subrs, charset, encoding,
    // charstrings, private
    let item = |r: &(usize, usize)| &cff[r.0..r.1];
    let name_idx = write_index(&names.iter().map(item).collect::<Vec<_>>());
    let string_idx = write_index(&strings.iter().map(item).collect::<Vec<_>>());
    let gsubr_idx = write_index(&gsubrs.iter().map(item).collect::<Vec<_>>());
    let cs_idx = write_index(&new_cs.iter().map(|c| c.as_slice()).collect::<Vec<_>>());
    let top_dict = |offs: &HashMap<u16, Vec<i64>>| -> Vec<u8> {
        let mut out = vec![];
        for (op, raw, _) in &entries {
            if let Some(vals) = offs.get(op) {
                for v in vals {
                    out.extend(int5(*v));
                }
            } else {
                out.extend(raw);
            }
            if *op >= 1200 {
                out.extend([12, (*op - 1200) as u8]);
            } else {
                out.push(*op as u8);
            }
        }
        out
    };
    let placeholder: HashMap<u16, Vec<i64>> = [(15, vec![0]), (16, vec![0]), (17, vec![0]), (18, vec![0, 0])].into_iter().filter(|(op, _)| entries.iter().any(|e| e.0 == *op)).collect();
    let top_len = write_index(&[&top_dict(&placeholder)]).len();
    let start = 4 + name_idx.len() + top_len + string_idx.len() + gsubr_idx.len();
    let mut offs: HashMap<u16, Vec<i64>> = HashMap::new();
    let mut p = start;
    if entries.iter().any(|e| e.0 == 15) {
        offs.insert(15, vec![charset_bytes.as_ref().map(|_| p as i64).unwrap_or(charset_off as i64)]);
    }
    p += charset_bytes.as_ref().map(|b| b.len()).unwrap_or(0);
    if entries.iter().any(|e| e.0 == 16) {
        offs.insert(16, vec![enc_bytes.as_ref().map(|_| p as i64).unwrap_or(enc_off as i64)]);
    }
    p += enc_bytes.as_ref().map(|b| b.len()).unwrap_or(0);
    offs.insert(17, vec![p as i64]);
    p += cs_idx.len();
    if private.is_some() {
        offs.insert(18, vec![priv_size as i64, p as i64]);
    }
    let top_idx = write_index(&[&top_dict(&offs)]);
    if top_idx.len() != top_len {
        return None;
    }
    let mut out = vec![1, 0, 4, 4];
    out.extend(name_idx);
    out.extend(top_idx);
    out.extend(string_idx);
    out.extend(gsubr_idx);
    if let Some(b) = charset_bytes {
        out.extend(b);
    }
    if let Some(b) = enc_bytes {
        out.extend(b);
    }
    out.extend(cs_idx);
    out.extend(priv_block);
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Embedding

/// Six capital letters naming a cut-down font, the same for the same glyphs.
fn subset_tag(ps: &str, keep: &BTreeSet<u16>) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in ps.bytes().chain(keep.iter().flat_map(|g| g.to_be_bytes())) {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    (0..6).map(|i| (b'A' + ((h >> (i * 8)) % 26) as u8) as char).collect()
}

fn ps_name_obj(s: &str) -> Object {
    Object::Name(s.chars().filter(|c| c.is_ascii_graphic() && !"()<>[]{}/%#".contains(*c)).collect::<String>().into_bytes())
}

/// The font descriptor for an embedded face.
fn descriptor(font: &FontRef, face: &Face, need: &Need, font_name: &str, symbolic: bool) -> Dictionary {
    let upem = font.head().map(|h| h.units_per_em()).unwrap_or(1000).max(1) as f64;
    let s = |v: f64| Object::Integer((v * 1000.0 / upem).round() as i64);
    let mut d = Dictionary::new();
    d.set("Type", Object::Name(b"FontDescriptor".to_vec()));
    d.set("FontName", ps_name_obj(font_name));
    let mut flags = if symbolic { 4 } else { 32 };
    if need.fixed {
        flags |= 1;
    }
    if need.serif {
        flags |= 2;
    }
    if face.italic {
        flags |= 64;
    }
    d.set("Flags", Object::Integer(flags));
    if let Ok(h) = font.head() {
        d.set("FontBBox", Object::Array(vec![s(h.x_min() as f64), s(h.y_min() as f64), s(h.x_max() as f64), s(h.y_max() as f64)]));
    }
    let angle = font.post().map(|p| p.italic_angle().to_f64()).unwrap_or(0.0);
    d.set("ItalicAngle", Object::Real(angle as f32));
    let (asc, desc) = font.hhea().map(|h| (h.ascender().to_i16() as f64, h.descender().to_i16() as f64)).unwrap_or((upem * 0.8, -upem * 0.2));
    d.set("Ascent", s(asc));
    d.set("Descent", s(desc));
    let cap = font.os2().ok().and_then(|o| o.s_cap_height()).map(|c| c as f64).filter(|c| *c > 0.0).unwrap_or(asc * 0.9);
    d.set("CapHeight", s(cap));
    let weight = font.os2().map(|o| o.us_weight_class()).unwrap_or(if face.bold { 700 } else { 400 }) as f64;
    d.set("StemV", Object::Integer((10.0 + 220.0 * ((weight - 50.0) / 900.0).powi(2)).round().max(50.0) as i64));
    d
}

/// Differences that turn a base encoding into these names.
fn differences(base: &[&str; 256], names: &BTreeMap<u32, String>) -> Vec<Object> {
    let mut out = vec![];
    let mut last: Option<u32> = None;
    for (c, n) in names {
        if *c < 256 && base[*c as usize] == n {
            continue;
        }
        if last != Some(c.wrapping_sub(1)) {
            out.push(Object::Integer(*c as i64));
        }
        out.push(Object::Name(n.clone().into_bytes()));
        last = Some(*c);
    }
    out
}

/// Embeds the face for one font: the font dictionary rewritten to match the program it now
/// carries, its widths kept. Returns what to tell the user when it can't.
pub fn embed_one(d: &mut PdfDoc, need: &Need, face: &Face) -> Result<Fit, String> {
    if let Some(p) = &need.problem {
        return Err(p.clone());
    }
    if let Some(why) = face.not_allowed() {
        return Err(why.into());
    }
    let l = Loaded::open(face).ok_or("its font file can't be read")?;
    let font = l.font();
    let fit = fit_with(need, face, &l, true);
    if fit.wrong_version {
        return Err(format!("{} on this computer is a different version from the one the PDF was made with", face.label()));
    }
    if fit.gids.is_empty() {
        return Err(format!("{} has none of the characters it shows", face.label()));
    }
    let doc = &mut d.doc;
    let Ok(fd) = doc.get_dictionary(need.id).cloned() else { return Err("the font is no longer in the document".into()) };
    let whole = need.whole || face.fs_type & 0x0100 != 0;
    let keep: BTreeSet<u16> = fit.gids.values().copied().collect();
    let tag = if whole { None } else { Some(subset_tag(&face.ps, &keep)) };
    let ps = if face.ps.is_empty() { face.full.replace(' ', "") } else { face.ps.clone() };
    let font_name = match &tag { Some(t) => format!("{t}+{ps}"), None => ps.clone() };
    let fi = font_info(doc, &fd);
    let upem = font.head().map(|h| h.units_per_em()).unwrap_or(1000).max(1) as f64;
    let hmtx = font.hmtx().ok();
    let adv = |g: u16| hmtx.as_ref().and_then(|h| h.advance(GlyphId::new(g as u32))).map(|a| (a as f64 * 1000.0 / upem).round()).unwrap_or(0.0);
    let mut fd = fd;
    match need.kind {
        Kind::Identity => {
            if face.cff {
                return Err(format!("{} has PostScript outlines; this font needs TrueType outlines", face.label()));
            }
            let prog = cut_truetype(&font, (!whole).then_some(&keep)).ok_or("its font file can't be cut down")?;
            let len = prog.len();
            let mut s = Stream::new(Dictionary::new(), prog);
            s.dict.set("Length1", Object::Integer(len as i64));
            let _ = s.compress();
            let file = doc.add_object(Object::Stream(s));
            let mut desc = descriptor(&font, face, need, &font_name, true);
            desc.set("FontFile2", Object::Reference(file));
            let desc_id = doc.add_object(Object::Dictionary(desc));
            let mut cid = descendant(doc, &fd).ok_or("the font has no descendant font")?;
            cid.set("BaseFont", ps_name_obj(&font_name));
            cid.set("FontDescriptor", Object::Reference(desc_id));
            cid.set("CIDToGIDMap", Object::Name(b"Identity".to_vec()));
            let df = get(doc, &fd, b"DescendantFonts").map(|o| as_list(doc, o)).unwrap_or_default();
            match df.first() {
                Some(Object::Reference(r)) => {
                    let r = *r;
                    doc.objects.insert(r, Object::Dictionary(cid));
                }
                _ => fd.set("DescendantFonts", Object::Array(vec![Object::Dictionary(cid)])),
            }
            fd.set("BaseFont", ps_name_obj(&font_name));
        }
        Kind::Simple { symbolic } => {
            let codes: Vec<u32> = fit.gids.keys().copied().collect();
            let (first, last) = (*codes.first().unwrap_or(&0), *codes.last().unwrap_or(&0));
            let widths: Vec<Object> = (first..=last)
                .map(|c| {
                    let w = fi.widths.get(&c).copied().or_else(|| fit.gids.get(&c).map(|g| adv(*g))).unwrap_or(0.0);
                    if w.fract() == 0.0 { Object::Integer(w as i64) } else { Object::Real(w as f32) }
                })
                .collect();
            let mut desc = descriptor(&font, face, need, &font_name, symbolic);
            if face.cff {
                let cff = font.table_data(Tag::new(b"CFF ")).ok_or("its font file has no CFF table")?;
                let prog = cut_cff(cff.as_bytes(), (!whole).then_some(&keep)).ok_or_else(|| format!("{} is a CID-keyed or unusual CFF font that TagCraft can't embed", face.label()))?;
                let mut sd = Dictionary::new();
                sd.set("Subtype", Object::Name(b"Type1C".to_vec()));
                let mut s = Stream::new(sd, prog);
                let _ = s.compress();
                let file = doc.add_object(Object::Stream(s));
                desc.set("FontFile3", Object::Reference(file));
                fd.set("Subtype", Object::Name(b"Type1".to_vec()));
                if symbolic {
                    fd.remove(b"Encoding");
                } else {
                    // name each code by the glyph the font calls it
                    let mut names: BTreeMap<u32, String> = BTreeMap::new();
                    for c in fit.gids.keys() {
                        if let Some(n) = fit.names.get(c).or_else(|| need.wants.get(c).and_then(|w| w.name.as_ref())) {
                            names.insert(*c, n.clone());
                        }
                    }
                    let mut e = Dictionary::new();
                    e.set("Type", Object::Name(b"Encoding".to_vec()));
                    e.set("BaseEncoding", Object::Name(b"WinAnsiEncoding".to_vec()));
                    let diff = differences(&crate::std14::WIN_ANSI, &names);
                    if !diff.is_empty() {
                        e.set("Differences", Object::Array(diff));
                    }
                    fd.set("Encoding", Object::Dictionary(e));
                }
            } else {
                let prog = cut_truetype(&font, (!whole).then_some(&keep)).ok_or("its font file can't be cut down")?;
                let len = prog.len();
                let mut s = Stream::new(Dictionary::new(), prog);
                s.dict.set("Length1", Object::Integer(len as i64));
                let _ = s.compress();
                let file = doc.add_object(Object::Stream(s));
                desc.set("FontFile2", Object::Reference(file));
                fd.set("Subtype", Object::Name(b"TrueType".to_vec()));
                if symbolic {
                    fd.remove(b"Encoding");
                } else {
                    let names: BTreeMap<u32, String> = fit.gids.keys().filter_map(|c| need.wants.get(c).and_then(|w| w.name.clone()).map(|n| (*c, n))).collect();
                    let diff = differences(&crate::std14::WIN_ANSI, &names);
                    if diff.is_empty() {
                        fd.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
                    } else {
                        let mut e = Dictionary::new();
                        e.set("Type", Object::Name(b"Encoding".to_vec()));
                        e.set("BaseEncoding", Object::Name(b"WinAnsiEncoding".to_vec()));
                        e.set("Differences", Object::Array(diff));
                        fd.set("Encoding", Object::Dictionary(e));
                    }
                }
            }
            let desc_id = doc.add_object(Object::Dictionary(desc));
            fd.set("FontDescriptor", Object::Reference(desc_id));
            fd.set("FirstChar", Object::Integer(first as i64));
            fd.set("LastChar", Object::Integer(last as i64));
            fd.set("Widths", Object::Array(widths));
            fd.set("BaseFont", ps_name_obj(&font_name));
        }
    }
    doc.objects.insert(need.id, Object::Dictionary(fd));
    Ok(fit)
}

/// The choice for each font: which installed face to embed (None: leave it).
pub type Choices = BTreeMap<ObjectId, Option<usize>>;

/// What Embed Fonts would do with no choices made: each font's own face where it's installed.
pub fn default_choices(needs: &[Need], faces: &[Face]) -> Choices {
    needs.iter().map(|n| (n.id, if n.problem.is_some() { None } else { find(faces, n.plain_name()).filter(|i| faces[*i].not_allowed().is_none()) })).collect()
}

/// Embeds the chosen faces, as one undo step; says what was embedded and what's left.
pub fn embed(d: &mut PdfDoc, choices: &Choices, faces: &[Face]) -> String {
    let needs = needs(d);
    if needs.is_empty() {
        return "Every font the pages use is embedded already.".into();
    }
    d.snapshot();
    let mut done = vec![];
    let mut left = vec![];
    for n in &needs {
        let name = n.plain_name().to_string();
        match choices.get(&n.id).copied().flatten() {
            Some(fi) => match faces.get(fi) {
                Some(face) => match embed_one(d, n, face) {
                    Ok(fit) => {
                        let what = if key(&face.ps) == key(&name) || face.matches(&key(&name)) { name.clone() } else { format!("{name} as {}", face.label()) };
                        let note = if fit.exact() { String::new() } else { format!(" ({})", fit.words(n)) };
                        done.push(format!("{what}{note}"));
                    }
                    Err(why) => left.push(format!("{name}: {why}")),
                },
                None => left.push(format!("{name}: that font is no longer installed")),
            },
            None => left.push(match &n.problem {
                Some(p) => format!("{name}: {p}"),
                None if find(faces, &name).is_none() => format!("{name}: not on this computer. Install it, or choose a font to use in its place"),
                None => format!("{name}: not chosen"),
            }),
        }
    }
    if done.is_empty() && left.len() == needs.len() {
        d.undo.pop();
    } else {
        d.dirty = true;
        d.content_changed = true;
        d.render_dirty = true;
    }
    let mut msg = String::new();
    if !done.is_empty() {
        msg.push_str(&format!("{} {} embedded: {}.", done.len(), if done.len() == 1 { "font" } else { "fonts" }, done.join("; ")));
    }
    if !left.is_empty() {
        if !msg.is_empty() {
            msg.push(' ');
        }
        msg.push_str(&format!("{} not embedded: {}.", left.len(), left.join("; ")));
    }
    msg
}

// ---------------------------------------------------------------------------------------------
// The checker: do an embedded font's widths agree with the font dictionary's? (PDF/UA-1 7.21.5)

/// An embedded font program, ready to measure.
enum Program {
    Sfnt(Vec<u8>),
    Cff(Vec<u8>),
    Type1(Box<read_fonts::ps::type1::Type1Font>),
}

/// The codes of a font the text shows whose width in the font dictionary differs from the
/// embedded font program's by more than 1/1000 em: (code, dictionary, program). None when the
/// font isn't embedded or its program can't be read.
pub(crate) fn width_mismatches(doc: &lopdf::Document, fd: &Dictionary, codes: &BTreeSet<u32>) -> Option<Vec<(u32, f64, f64)>> {
    let sub = get_name(doc, fd, b"Subtype").unwrap_or_default();
    let cid = if sub == "Type0" {
        if !matches!(get_name(doc, fd, b"Encoding").as_deref(), Some("Identity-H" | "Identity-V")) {
            return None;
        }
        Some(descendant(doc, fd)?)
    } else {
        None
    };
    let desc = descriptor_of(doc, fd)?;
    let stream = |k: &[u8]| match get(doc, &desc, k) {
        Some(Object::Stream(s)) => Some((s.decompressed_content().unwrap_or_else(|_| s.content.clone()), get_name(doc, &s.dict, b"Subtype"))),
        _ => None,
    };
    let prog = if let Some((b, _)) = stream(b"FontFile2") {
        Program::Sfnt(b)
    } else if let Some((b, st)) = stream(b"FontFile3") {
        if st.as_deref() == Some("OpenType") { Program::Sfnt(b) } else { Program::Cff(b) }
    } else if let Some((b, _)) = stream(b"FontFile") {
        Program::Type1(Box::new(read_fonts::ps::type1::Type1Font::new(&b).ok()?))
    } else {
        return None;
    };
    let fi = font_info(doc, fd);
    let flags = get_int(doc, &desc, b"Flags").unwrap_or(0);
    let symbolic = flags & 4 != 0 && flags & 32 == 0;
    let names = if cid.is_none() && !symbolic && fd.has(b"Encoding") { Some(encoding_names(doc, fd, sub == "TrueType")) } else { None };
    let name_of = |c: u32| names.as_ref().and_then(|n| n.get(c as usize).cloned().flatten());
    let cid_to_gid: Option<Vec<u8>> = cid.as_ref().and_then(|c| match get(doc, c, b"CIDToGIDMap") {
        Some(Object::Stream(s)) => Some(s.decompressed_content().unwrap_or_else(|_| s.content.clone())),
        _ => None,
    });
    let mut out = vec![];
    let pdf_w = |c: u32| -> Option<f64> {
        match fi.widths.get(&c) {
            Some(w) => Some(*w),
            None if cid.is_some() => Some(fi.default_w),
            None => None,
        }
    };
    match &prog {
        Program::Sfnt(b) => {
            let font = FontRef::new(b).ok()?;
            let upem = font.head().ok()?.units_per_em().max(1) as f64;
            let hmtx = font.hmtx().ok()?;
            let uni = subtable(&font, &[(3, Some(10)), (3, Some(1)), (0, None)]);
            let (s30, s10) = (subtable(&font, &[(3, Some(0))]), subtable(&font, &[(1, Some(0))]));
            let mut posts: Option<HashMap<String, u16>> = None;
            for c in codes {
                let g: Option<u32> = if cid.is_some() {
                    match &cid_to_gid {
                        Some(m) => m.get(2 * *c as usize..2 * *c as usize + 2).map(|x| u16::from_be_bytes([x[0], x[1]]) as u32),
                        None => Some(*c),
                    }
                } else if let Some(n) = name_of(*c) {
                    name_char(&n).and_then(|ch| lookup(&uni, ch as u32)).or_else(|| posts.get_or_insert_with(|| post_names(&font)).get(&n).copied()).map(|g| g as u32)
                } else {
                    lookup(&s30, 0xF000 + c).or_else(|| lookup(&s30, *c)).or_else(|| lookup(&s10, *c)).or_else(|| lookup(&uni, *c)).map(|g| g as u32)
                };
                let Some(g) = g.filter(|g| *g != 0) else { continue };
                let (Some(pw), Some(a)) = (pdf_w(*c), hmtx.advance(GlyphId::new(g))) else { continue };
                let fw = a as f64 * 1000.0 / upem;
                if (pw - fw).abs() > 1.0 {
                    out.push((*c, pw, fw));
                }
            }
        }
        Program::Cff(b) => {
            let cff = read_fonts::ps::cff::CffFontRef::new_cff(b, 0, None).ok()?;
            let upem = cff.upem().max(1) as f64;
            let cs = cff.charset();
            let by_name: HashMap<String, u32> = match (&cs, names.is_some() && !cff.is_cid()) {
                (Some(cs), true) => cs.iter().filter_map(|(g, sid)| cff.string(sid).map(|s| (String::from_utf8_lossy(s).into_owned(), g.to_u32()))).collect(),
                _ => HashMap::new(),
            };
            let enc = cff.encoding();
            for c in codes {
                let g = if cid.is_some() {
                    if cff.is_cid() { cs.as_ref().and_then(|cs| cs.glyph_id(read_fonts::ps::Sid::new(*c as u16))).map(|g| g.to_u32()) } else { Some(*c) }
                } else if let Some(n) = name_of(*c) {
                    by_name.get(&n).copied()
                } else {
                    enc.as_ref().and_then(|e| e.map(*c as u8)).map(|g| g.to_u32())
                };
                let Some(g) = g.filter(|g| *g != 0) else { continue };
                let gid = GlyphId::new(g);
                let Some(sf) = cff.subfont_index(gid).and_then(|i| cff.subfont(i, &[]).ok()) else { continue };
                let (Some(pw), Ok(Some(a))) = (pdf_w(*c), cff.advance(&sf, gid, &[], None)) else { continue };
                let fw = a as f64 * 1000.0 / upem;
                if (pw - fw).abs() > 1.0 {
                    out.push((*c, pw, fw));
                }
            }
        }
        Program::Type1(t1) => {
            let upem = t1.upem().max(1) as f64;
            let by_name: HashMap<&str, u32> = t1.glyph_names().map(|(g, n)| (n, g.to_u32())).collect();
            let enc = t1.encoding();
            for c in codes {
                let g = match name_of(*c) {
                    Some(n) => by_name.get(n.as_str()).copied(),
                    None => enc.as_ref().and_then(|e| e.map(*c as u8)).map(|g| g.to_u32()),
                };
                let Some(g) = g.filter(|g| *g != 0) else { continue };
                let (Some(pw), Ok(Some(a))) = (pdf_w(*c), t1.advance(GlyphId::new(g), None)) else { continue };
                let fw = a as f64 * 1000.0 / upem;
                if (pw - fw).abs() > 1.0 {
                    out.push((*c, pw, fw));
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "fontembed_tests.rs"]
mod tests;
