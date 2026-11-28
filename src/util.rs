//! Small helpers for reading and writing PDF objects.

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

/// Follows references until a direct object is reached (bounded to avoid loops).
pub fn deref<'a>(doc: &'a Document, mut o: &'a Object) -> &'a Object {
    for _ in 0..16 {
        match o {
            Object::Reference(id) => match doc.get_object(*id) {
                Ok(n) => o = n,
                Err(_) => return &Object::Null,
            },
            _ => return o,
        }
    }
    o
}

pub fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| deref(doc, o)).filter(|o| !matches!(o, Object::Null))
}

pub fn get_dict<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    match get(doc, d, key)? {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

pub fn get_name(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<String> {
    get(doc, d, key).and_then(name_of)
}

pub fn get_text(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<String> {
    get(doc, d, key).and_then(text_of)
}

pub fn get_num(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<f64> {
    get(doc, d, key).and_then(num_of)
}

pub fn get_int(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<i64> {
    match get(doc, d, key)? {
        Object::Integer(i) => Some(*i),
        Object::Real(r) => Some(*r as i64),
        _ => None,
    }
}

pub fn get_bool(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<bool> {
    match get(doc, d, key)? {
        Object::Boolean(b) => Some(*b),
        _ => None,
    }
}

pub fn ref_of(d: &Dictionary, key: &[u8]) -> Option<ObjectId> {
    match d.get(key).ok()? {
        Object::Reference(id) => Some(*id),
        _ => None,
    }
}

pub fn name_of(o: &Object) -> Option<String> {
    match o {
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        _ => None,
    }
}

pub fn num_of(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r as f64),
        _ => None,
    }
}

/// Decodes a PDF text string (UTF-16BE with BOM, UTF-8 with BOM, or PDFDocEncoding).
pub fn text_of(o: &Object) -> Option<String> {
    match o {
        Object::String(b, _) => Some(decode_text(b)),
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        _ => None,
    }
}

pub fn decode_text(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xFE && b[1] == 0xFF {
        let units: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| if c.len() == 2 { u16::from_be_bytes([c[0], c[1]]) } else { c[0] as u16 })
            .collect();
        return String::from_utf16_lossy(&units).replace('\u{1b}', "");
    }
    if b.len() >= 3 && b[0] == 0xEF && b[1] == 0xBB && b[2] == 0xBF {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    b.iter().map(|&c| pdfdoc_char(c)).collect()
}

fn pdfdoc_char(c: u8) -> char {
    match c {
        0x80 => '•', 0x81 => '†', 0x82 => '‡', 0x83 => '…', 0x84 => '—', 0x85 => '–',
        0x86 => 'ƒ', 0x87 => '⁄', 0x88 => '‹', 0x89 => '›', 0x8A => '−', 0x8B => '‰',
        0x8C => '„', 0x8D => '“', 0x8E => '”', 0x8F => '‘', 0x90 => '’', 0x91 => '‚',
        0x92 => '™', 0x93 => 'ﬁ', 0x94 => 'ﬂ', 0x95 => 'Ł', 0x96 => 'Œ', 0x97 => 'Š',
        0x98 => 'Ÿ', 0x99 => 'Ž', 0x9A => 'ı', 0x9B => 'ł', 0x9C => 'œ', 0x9D => 'š',
        0x9E => 'ž', 0xA0 => '€',
        _ => c as char,
    }
}

/// Encodes a text string: plain bytes when it is ASCII, UTF-16BE with a byte order mark otherwise.
pub fn text_obj(s: &str) -> Object {
    if s.is_ascii() {
        Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
    } else {
        let mut v = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            v.extend_from_slice(&u.to_be_bytes());
        }
        Object::String(v, StringFormat::Hexadecimal)
    }
}

pub fn name_obj(s: &str) -> Object {
    Object::Name(s.as_bytes().to_vec())
}

/// Returns the items of an object that may be a single item or an array.
pub fn as_list(doc: &Document, o: &Object) -> Vec<Object> {
    match deref(doc, o) {
        Object::Array(a) => a.clone(),
        Object::Null => vec![],
        _ => vec![o.clone()],
    }
}

pub fn rect_of(doc: &Document, o: &Object) -> Option<[f64; 4]> {
    if let Object::Array(a) = deref(doc, o) {
        if a.len() == 4 {
            let v: Vec<f64> = a.iter().filter_map(|x| num_of(deref(doc, x))).collect();
            if v.len() == 4 {
                return Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])]);
            }
        }
    }
    None
}

/// Checks a language tag against the BCP 47 / RFC 3066 shape: primary subtag of 2-3 letters
/// (or "i"/"x" registrations), then alphanumeric subtags of up to 8 characters.
pub fn lang_syntax_ok(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let mut parts = s.split('-');
    let first = parts.next().unwrap_or("");
    let first_ok = (first.len() >= 2 && first.len() <= 8 && first.chars().all(|c| c.is_ascii_alphabetic()))
        || first.eq_ignore_ascii_case("i")
        || first.eq_ignore_ascii_case("x");
    first_ok && parts.all(|p| !p.is_empty() && p.len() <= 8 && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

pub fn short(s: &str, n: usize) -> String {
    let s = s.replace(['\n', '\r', '\t'], " ");
    if s.chars().count() <= n {
        s
    } else {
        let mut t: String = s.chars().take(n).collect();
        t.push('…');
        t
    }
}
