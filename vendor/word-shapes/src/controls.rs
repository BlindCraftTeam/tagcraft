//! The controls of forms made with Word's Control Toolbox (ActiveX: check boxes, option buttons,
//! text boxes, lists, buttons, and the ones of saved web pages). A Word file shows each as a
//! picture and keeps its properties apart; they are read here ([MS-OFORMS] 2.2), and go with the
//! picture through the document's model.

use craft_wordmodel::graphic::EmbeddedRef;
use craft_wordmodel::para::InlineObject;
use std::sync::Arc;

/// The most characters kept of a control's text.
const MAX_TEXT: usize = 65_536;
/// The most choices kept of a list.
const MAX_CHOICES: usize = 5_000;
/// Marks the entry of an object's own data that holds its control.
const MARK: &str = "tagcraft:control";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Check,
    Radio,
    Text,
    /// A list to choose from, open or drop-down.
    List,
    /// Anything a reader has nothing to fill in with: a button, a label.
    #[default]
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub kind: Kind,
    /// The control's own name in the document.
    pub name: String,
    /// The words it shows beside its box or on its button.
    pub caption: String,
    /// The text it holds.
    pub value: String,
    pub checked: bool,
    /// The option buttons of one name are one question.
    pub group: String,
    /// The choices of a list, as (what is shown, what is stored).
    pub choices: Vec<(String, String)>,
    /// A list whose reader may type an answer of their own.
    pub editable: bool,
    /// A drop-down list, with its arrow on the right.
    pub drops: bool,
    pub multi_line: bool,
    pub password: bool,
    pub max_len: Option<u32>,
    pub read_only: bool,
    /// The box is on the right of its words.
    pub box_right: bool,
    /// Its edge is drawn sunken; otherwise there is a line round it, or nothing.
    pub sunken: bool,
    pub edge: Option<[u8; 3]>,
    pub back: [u8; 3],
    pub fore: [u8; 3],
    /// The size of its text in points, and its font.
    pub size: f32,
    pub font: String,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            kind: Kind::Other,
            name: String::new(),
            caption: String::new(),
            value: String::new(),
            checked: false,
            group: String::new(),
            choices: Vec::new(),
            editable: false,
            drops: false,
            multi_line: false,
            password: false,
            max_len: None,
            read_only: false,
            box_right: false,
            sunken: true,
            edge: None,
            back: [255; 3],
            fore: [0; 3],
            size: 8.25,
            font: "Tahoma".into(),
        }
    }
}

/// The class of a control: from its class ID, or its name in a `CONTROL` field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Morph(Kind),
    Button,
    Label,
    /// A saved web page's: its bytes are its HTML.
    Web,
}

fn class(id: &str) -> Option<Class> {
    let id = id.trim().trim_matches(['{', '}']).to_ascii_lowercase();
    Some(match id.as_str() {
        "8bd21d10-ec42-11ce-9e0d-00aa006002f3" | "forms.textbox.1" => Class::Morph(Kind::Text),
        "8bd21d20-ec42-11ce-9e0d-00aa006002f3" | "forms.listbox.1" => Class::Morph(Kind::List),
        "8bd21d30-ec42-11ce-9e0d-00aa006002f3" | "forms.combobox.1" => Class::Morph(Kind::List),
        "8bd21d40-ec42-11ce-9e0d-00aa006002f3" | "forms.checkbox.1" => Class::Morph(Kind::Check),
        "8bd21d50-ec42-11ce-9e0d-00aa006002f3" | "forms.optionbutton.1" => Class::Morph(Kind::Radio),
        "8bd21d60-ec42-11ce-9e0d-00aa006002f3" | "forms.togglebutton.1" => Class::Morph(Kind::Other),
        "d7053240-ce69-11cd-a777-00dd01143c57" | "forms.commandbutton.1" => Class::Button,
        "978c9e23-d4b0-11ce-bf2d-00aa003f40d0" | "forms.label.1" => Class::Label,
        _ if id.starts_with("5512d1") && id.ends_with("-5cc6-11cf-8d67-00aa00bdce1d") => Class::Web,
        _ if id.starts_with("forms.html:") => Class::Web,
        _ => return None,
    })
}

/// Reads bytes in order; past the end everything is nothing.
struct Bytes<'a> {
    all: &'a [u8],
    /// Where the block being read starts: its values are aligned from there.
    from: usize,
    at: usize,
}

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let part = self.all.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(part)
    }

    fn align(&mut self, n: usize) {
        self.at += (n - (self.at - self.from) % n) % n;
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.align(2);
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// The text a count of bytes tells of ([MS-OFORMS] 2.4.14): one byte a character where the
    /// count's top bit is set, else two.
    fn text(&mut self, count: u32) -> Option<String> {
        self.align(4);
        let bytes = self.take((count & 0x7FFF_FFFF) as usize)?;
        let mut s: String = match count & 0x8000_0000 {
            0 => utf16(bytes),
            _ => bytes.iter().map(|b| char::from(*b)).collect(),
        };
        if let Some((end, _)) = s.char_indices().nth(MAX_TEXT) {
            s.truncate(end);
        }
        Some(s.trim_end_matches('\0').to_string())
    }
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// A colour: red, green and blue, or the number of one of Windows' own.
fn colour(c: u32) -> [u8; 3] {
    let [r, g, b, kind] = c.to_le_bytes();
    if kind & 0x80 == 0 {
        return [r, g, b];
    }
    match r {
        0x05 | 0x09 | 0x0E | 0x14 => [255; 3],
        0x01 | 0x10 | 0x0C => [0xA0; 3],
        0x02 | 0x0D => [0, 0x78, 0xD7],
        0x03 | 0x04 | 0x0F | 0x16 => [0xF0; 3],
        0x11 => [0x6D; 3],
        0x15 => [0x69; 3],
        0x18 => [255, 255, 0xE1],
        _ => [0; 3],
    }
}

/// The text's font and size, after a control's own properties ([MS-OFORMS] 2.2.8, TextProps).
fn text_props(b: &mut Bytes, c: &mut Control) -> Option<()> {
    b.from = b.at;
    b.take(4)?;
    let mask = b.u32()?;
    let on = |bit: u32| mask >> bit & 1 != 0;
    let name = if on(0) { Some(b.u32()?) } else { None };
    if on(1) {
        b.u32()?;
    }
    if on(2) {
        // some programs count it in other units: no one writes a form in letters this small
        let size = b.u32()? as f32 / 20.0;
        c.size = if size < 4.0 { c.size } else { size.min(400.0) };
    }
    if on(4) {
        b.u8()?;
    }
    if on(5) {
        b.u8()?;
    }
    if on(6) {
        b.u8()?;
    }
    if on(7) {
        b.u16()?;
    }
    if let Some(n) = name {
        c.font = b.text(n).filter(|f| !f.is_empty())?;
    }
    Some(())
}

/// The bits of `VariousPropertyBits` ([MS-OFORMS] 2.4.19).
const ENABLED: u32 = 1 << 1;
const LOCKED: u32 = 1 << 2;
const BOX_RIGHT: u32 = 1 << 13;
const EDITABLE: u32 = 1 << 14;
const MULTI_LINE: u32 = 1 << 31;

/// A check box, option button, text box or list ([MS-OFORMS] 2.2.5, MorphDataControl).
fn morph(b: &mut Bytes, kind: Kind) -> Option<Control> {
    let mut c = Control { kind, ..Default::default() };
    b.take(4)?;
    let mask = u64::from(b.u32()?) | u64::from(b.u32()?) << 32;
    let on = |bit: u32| mask >> bit & 1 != 0;
    let bits = if on(0) { b.u32()? } else { 0x2C80_081B };
    c.read_only = bits & ENABLED == 0 || bits & LOCKED != 0;
    c.box_right = bits & BOX_RIGHT != 0;
    c.multi_line = bits & MULTI_LINE != 0;
    c.editable = bits & EDITABLE != 0;
    if on(1) {
        c.back = colour(b.u32()?);
    }
    if on(2) {
        c.fore = colour(b.u32()?);
    }
    if on(3) {
        c.max_len = Some(b.u32()?).filter(|n| *n > 0);
    }
    let lined = on(4) && b.u8()? == 1;
    if on(5) {
        b.u8()?;
    }
    let style = if on(6) { b.u8()? } else { 1 };
    if on(7) {
        b.u8()?;
    }
    if on(9) {
        c.password = b.u16()? != 0;
    }
    if on(10) {
        b.u32()?;
    }
    for bit in 11..=15 {
        if on(bit) {
            b.u16()?;
        }
    }
    for bit in [16, 17, 18, 20, 21] {
        if on(bit) {
            b.u8()?;
        }
    }
    let value = if on(22) { Some(b.u32()?) } else { None };
    let caption = if on(23) { Some(b.u32()?) } else { None };
    if on(24) {
        b.u32()?;
    }
    let line = if on(25) { colour(b.u32()?) } else { [0; 3] };
    c.sunken = !lined && (!on(26) || b.u32()? != 0);
    c.edge = lined.then_some(line);
    for bit in 27..=29 {
        if on(bit) {
            b.u16()?;
        }
    }
    let group = if on(32) { Some(b.u32()?) } else { None };
    b.align(4);
    if on(8) {
        b.take(8)?;
    }
    if let Some(n) = value {
        c.value = b.text(n)?;
    }
    if let Some(n) = caption {
        c.caption = b.text(n)?;
    }
    if let Some(n) = group {
        c.group = b.text(n)?;
    }
    b.align(4);
    for bit in [27, 28] {
        // a picture's own bytes follow: the text's font is after them, and stays Word's usual one
        if on(bit) {
            b.at = b.all.len();
        }
    }
    text_props(b, &mut c);
    c.checked = c.value.trim() == "1";
    c.drops = matches!(style, 3 | 7);
    c.editable &= style == 3;
    if matches!(kind, Kind::Check | Kind::Radio) {
        c.value.clear();
    }
    Some(c)
}

/// A button ([MS-OFORMS] 2.2.1) or a label (2.2.4): the words on it.
fn worded(b: &mut Bytes, label: bool) -> Option<Control> {
    let mut c = Control { back: [0xF0; 3], ..Default::default() };
    b.take(4)?;
    let mask = b.u32()?;
    let on = |bit: u32| mask >> bit & 1 != 0;
    if on(0) {
        c.fore = colour(b.u32()?);
    }
    if on(1) {
        c.back = colour(b.u32()?);
    }
    if on(2) {
        b.u32()?;
    }
    let caption = if on(3) { Some(b.u32()?) } else { None };
    if on(4) {
        b.u32()?;
    }
    if on(6) {
        b.u8()?;
    }
    if label && on(7) {
        b.u32()?;
    }
    for bit in if label { 8..=12 } else { 7..=10 } {
        // whether a button takes the focus is in the mask alone
        if on(bit) && (label || bit != 9) {
            b.u16()?;
        }
    }
    b.align(4);
    c.caption = b.text(caption?)?;
    c.sunken = !label;
    b.align(4);
    if on(5) {
        b.take(8)?;
        text_props(b, &mut c);
    }
    Some(c)
}

/// The words of HTML with its character references resolved, and one space between them.
fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let ch = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "nbsp" => Some('\u{A0}'),
            n => {
                let n = n.strip_prefix('#')?;
                let code = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (ch, end) {
            (Some(ch), Some(e)) => {
                out.push(ch);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The attributes of one HTML tag, their names in small letters.
fn attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let end = rest.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(rest.len());
        if end == 0 || out.len() > 100 {
            return out;
        }
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(v) = rest.strip_prefix('=') {
            let v = v.trim_start();
            let (from, close) = match v.chars().next() {
                Some(q @ ('"' | '\'')) => (1, v[1..].find(q).map(|i| i + 1)),
                _ => (0, v.find(char::is_whitespace)),
            };
            let close = close.unwrap_or(v.len());
            value = &v[from..close];
            rest = v.get(close + from..).unwrap_or("");
        }
        out.push((name, plain(value)));
    }
}

/// A saved web page's control, from its HTML.
fn web(html: &str) -> Option<Control> {
    let html = html.trim_start_matches('\u{FEFF}').trim();
    let open = html.strip_prefix('<')?;
    let end = open.find('>')?;
    let (tag, after) = (&open[..end], &open[end + 1..]);
    let (name, tag) = tag.split_at(tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len()));
    let attrs = attrs(tag);
    let get = |n: &str| attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let mut c = Control { name: get("name").unwrap_or_default(), size: 10.0, font: "Times New Roman".into(), ..Default::default() };
    c.read_only = get("readonly").is_some() || get("disabled").is_some();
    c.max_len = get("maxlength").and_then(|n| n.parse().ok()).filter(|n| *n > 0);
    let value = get("value").unwrap_or_default();
    match name.to_ascii_lowercase().as_str() {
        "input" => match get("type").unwrap_or_default().to_ascii_lowercase().as_str() {
            t @ ("checkbox" | "radio") => {
                c.kind = if t == "radio" { Kind::Radio } else { Kind::Check };
                c.checked = get("checked").is_some();
                c.group = if t == "radio" { std::mem::take(&mut c.name) } else { String::new() };
            }
            "submit" | "reset" | "button" => c.caption = value,
            "image" => c.caption = get("alt").unwrap_or_default(),
            "hidden" => return None,
            t => {
                c.kind = Kind::Text;
                c.password = t == "password";
                c.value = value;
            }
        },
        "textarea" => {
            c.kind = Kind::Text;
            c.multi_line = true;
            let text = after.split_once("</").map_or(after, |(t, _)| t);
            c.value = text.lines().map(plain).collect::<Vec<_>>().join("\n").trim().to_string();
        }
        "select" => {
            c.kind = Kind::List;
            c.drops = get("size").is_none_or(|n| n.trim() == "1");
            for part in after.split('<').skip(1).take(MAX_CHOICES) {
                let Some((tag, text)) = part.split_once('>') else { continue };
                if !tag.get(..6).is_some_and(|t| t.eq_ignore_ascii_case("option")) {
                    continue;
                }
                let own = self::attrs(&tag[6..]);
                let shown = plain(text);
                let stored = own.iter().find(|(k, _)| k == "value").map_or_else(|| shown.clone(), |(_, v)| v.clone());
                if own.iter().any(|(k, _)| k == "selected") {
                    c.value = shown.clone();
                }
                c.choices.push((shown, stored));
            }
            if c.drops && c.value.is_empty() {
                c.value = c.choices.first().map(|(shown, _)| shown.clone()).unwrap_or_default();
            }
        }
        _ => return None,
    }
    Some(c)
}

impl Control {
    /// The control of class `id` (a class ID, or its name in a `CONTROL` field) whose own bytes are
    /// `contents`. One whose bytes tell nothing still says what kind it is.
    pub fn read(id: &str, name: &str, contents: &[u8]) -> Option<Self> {
        let class = class(id)?;
        let mut b = Bytes { all: contents, from: 0, at: 0 };
        let read = match class {
            Class::Morph(kind) => morph(&mut b, kind).or(Some(Self { kind, ..Default::default() })),
            Class::Button => worded(&mut b, false),
            Class::Label => worded(&mut b, true),
            Class::Web => {
                // its class ID may stand before its HTML
                let at = contents.windows(4).position(|w| w[0] == b'<' && w[1] == 0 && w[2].is_ascii_alphabetic() && w[3] == 0)?;
                web(&utf16(&contents[at..]))
            }
        };
        let mut c = read?;
        if c.name.is_empty() {
            c.name = name.trim().to_string();
        }
        Some(c)
    }

    /// Goes with the picture that shows it. A picture no reader can fill in is described by the
    /// words it shows, where nothing else describes it.
    pub fn attach(self, object: &mut InlineObject) {
        let InlineObject::Image { alt, ole, .. } = object else { return };
        if alt.trim().is_empty() && !self.caption.trim().is_empty() {
            *alt = self.caption.trim().to_string();
        }
        let mut data = ole.as_deref().cloned().unwrap_or_default();
        data.refs.push(EmbeddedRef { id: MARK.into(), kind: String::new(), target: self.json(), external: true });
        *ole = Some(Arc::new(data));
    }

    /// The control an object shows, when a reader can fill it in.
    pub fn of(object: &InlineObject) -> Option<Self> {
        let InlineObject::Image { ole: Some(data), .. } = object else { return None };
        Self::kept(data.refs.iter().map(|r| (r.id.as_str(), r.target.as_str())))
    }

    /// [`Control::of`], from the IDs and targets of the parts an object keeps.
    pub fn kept<'a>(mut parts: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Self> {
        let json = parts.find(|(id, _)| *id == MARK)?.1;
        Self::from_json(json).filter(|c| c.kind != Kind::Other)
    }

    fn from_json(json: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let b = |k: &str| v[k].as_bool().unwrap_or_default();
        let rgb = |v: &serde_json::Value| -> Option<[u8; 3]> {
            let n = v.as_u64()?;
            Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
        };
        let pair = |p: &serde_json::Value| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string()));
        Some(Self {
            kind: match v["kind"].as_u64()? {
                0 => Kind::Check,
                1 => Kind::Radio,
                2 => Kind::Text,
                3 => Kind::List,
                _ => Kind::Other,
            },
            name: s("name"),
            caption: s("caption"),
            value: s("value"),
            checked: b("checked"),
            group: s("group"),
            choices: v["choices"].as_array().map(|a| a.iter().filter_map(pair).collect()).unwrap_or_default(),
            editable: b("editable"),
            drops: b("drops"),
            multi_line: b("multi"),
            password: b("password"),
            max_len: v["max"].as_u64().and_then(|n| u32::try_from(n).ok()),
            read_only: b("only"),
            box_right: b("right"),
            sunken: b("sunken"),
            edge: rgb(&v["edge"]),
            back: rgb(&v["back"])?,
            fore: rgb(&v["fore"])?,
            size: v["size"].as_f64()? as f32,
            font: s("font"),
        })
    }

    fn json(&self) -> String {
        let rgb = |[r, g, b]: [u8; 3]| u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        let kind = match self.kind {
            Kind::Check => 0,
            Kind::Radio => 1,
            Kind::Text => 2,
            Kind::List => 3,
            Kind::Other => 4,
        };
        serde_json::json!({
            "kind": kind, "name": self.name, "caption": self.caption, "value": self.value, "checked": self.checked,
            "group": self.group, "choices": self.choices, "editable": self.editable, "drops": self.drops,
            "multi": self.multi_line, "password": self.password, "max": self.max_len, "only": self.read_only,
            "right": self.box_right, "sunken": self.sunken, "edge": self.edge.map(rgb), "back": rgb(self.back),
            "fore": rgb(self.fore), "size": self.size, "font": self.font,
        })
        .to_string()
    }

    /// Where the box or circle of a check box or option button is in a picture of the control, in
    /// points from the picture's top left corner (left, top, right, bottom): Windows draws it 13
    /// dots wide at the middle of the control's height, at the end its words are not.
    pub fn box_in(&self, w: f32, h: f32) -> [f32; 4] {
        let side = 9.75f32.min(w).min(h);
        // a web page's has nothing but its box
        let left = match (self.caption.is_empty(), self.box_right) {
            (true, _) if w < 2.5 * side => (w - side) / 2.0,
            (_, true) => (w - side - 0.75).max(0.0),
            _ => 0.75f32.min(w - side),
        };
        // on whole dots, of which an inch has 96
        let top = ((h - side) / 2.0 / 0.75).floor() * 0.75;
        [left, top, left + side, top + side]
    }
}

/// Writes the records of an enhanced metafile, in twentieths of a point.
struct Emf {
    records: Vec<u8>,
    count: u32,
}

impl Emf {
    fn record(&mut self, kind: u32, values: &[i32], rest: &[u8]) {
        let size = 8 + 4 * values.len() + rest.len().next_multiple_of(4);
        self.records.extend(kind.to_le_bytes());
        self.records.extend((size as u32).to_le_bytes());
        for v in values {
            self.records.extend(v.to_le_bytes());
        }
        self.records.extend(rest);
        self.records.resize(self.records.len().next_multiple_of(4), 0);
        self.count += 1;
    }

    /// A rectangle or an ellipse with a line round it, or none.
    fn figure(&mut self, round: bool, [l, t, r, b]: [f32; 4], line: Option<[u8; 3]>, fill: [u8; 3]) {
        let c = |[r, g, b]: [u8; 3]| i32::from_le_bytes([r, g, b, 0]);
        let twips = |v: f32| (v * 20.0).round() as i32;
        self.record(38, &[1, if line.is_some() { 0 } else { 5 }, 15, 0, c(line.unwrap_or_default())], &[]);
        self.record(39, &[2, 0, c(fill), 0], &[]);
        self.record(37, &[1], &[]);
        self.record(37, &[2], &[]);
        self.record(if round { 42 } else { 43 }, &[twips(l), twips(t), twips(r), twips(b)], &[]);
        self.record(40, &[1], &[]);
        self.record(40, &[2], &[]);
    }

    fn finish(mut self, w: f32, h: f32) -> Vec<u8> {
        self.record(14, &[0, 16, 20], &[]);
        let (tw, th) = ((w * 20.0).round() as i32, (h * 20.0).round() as i32);
        let mm = |v: f32| (v * 2540.0 / 72.0).round() as i32;
        let size = (88 + self.records.len()) as i32;
        // the page it is measured on: 720 points, 14400 dots, 254 millimetres
        let head = [1, 88, 0, 0, tw, th, 0, 0, mm(w), mm(h), 0x464D_4520, 0x1_0000, size, self.count as i32 + 1, 3, 0, 0, 0, 14_400, 14_400, 254, 254];
        head.iter().flat_map(|v: &i32| v.to_le_bytes()).chain(self.records).collect()
    }
}

impl Control {
    /// A picture of the control, `w` by `h` points, for a file that gives none.
    pub fn picture(&self, w: f32, h: f32) -> Vec<u8> {
        let mut e = Emf { records: Vec::new(), count: 0 };
        let grey = [0x69; 3];
        let boxed = matches!(self.kind, Kind::Check | Kind::Radio);
        let line = self.edge.or((self.sunken && !boxed).then_some(grey));
        e.figure(false, [0.0, 0.0, w, h], line, self.back);
        let mut x = if boxed || self.kind == Kind::Other { 0.0 } else { 3.0 };
        if boxed {
            let at = self.box_in(w, h);
            e.figure(self.kind == Kind::Radio, at, Some(grey), [255; 3]);
            x = if self.box_right { 0.0 } else { at[2] + 3.0 };
        }
        let text = if boxed || self.kind == Kind::Other { &self.caption } else { &self.value };
        let [r, g, b] = self.fore;
        e.record(18, &[1], &[]);
        e.record(24, &[i32::from_le_bytes([r, g, b, 0])], &[]);
        // LOGFONTW: the height, then what is left as the font has it, and its name
        let mut font: Vec<u8> = (-(self.size * 20.0).round() as i32).to_le_bytes().to_vec();
        font.resize(28, 0);
        font.extend(self.font.encode_utf16().take(31).flat_map(u16::to_le_bytes));
        font.resize(92 + 320, 0);
        e.record(82, &[3], &font);
        e.record(37, &[3], &[]);
        let step = self.size * 1.2;
        let lines = text.lines().take(1000).filter(|_| !self.password);
        let top = if self.multi_line { 2.0 } else { ((h - step) / 2.0).max(0.0) };
        for (i, line) in lines.enumerate() {
            let y = top + i as f32 * step;
            if y > h {
                break;
            }
            let units: Vec<u16> = line.encode_utf16().collect();
            let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
            let (x, y) = ((x * 20.0) as i32, (y * 20.0) as i32);
            e.record(84, &[0, 0, 0, 0, 1, 0, 0, x, y, units.len() as i32, 76, 0, 0, 0, 0, 0, 0], &bytes);
        }
        e.finish(w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
    }

    #[test]
    fn a_check_box_says_its_words_its_state_and_its_colours() {
        let c = Control::read(
            "{8BD21D40-EC42-11CE-9E0D-00AA006002F3}",
            "CheckBox1",
            &hex("000244004601c080010000000d0000800a00008004000000010000800e00008006000080d91000000707000031006f00437573746f6d2043617074696f6e00005368656574312043000218003500000007000080e1000000ee02000043616c6962726900"),
        )
        .unwrap();
        assert_eq!((c.kind, c.checked, c.caption.as_str(), c.group.as_str(), c.name.as_str()), (Kind::Check, true, "Custom Caption", "Sheet1", "CheckBox1"));
        assert_eq!((c.back, c.size, c.font.as_str(), c.read_only), ([0, 0x78, 0xD7], 11.25, "Calibri", false));
    }

    #[test]
    fn option_buttons_of_one_question_share_a_group() {
        let c = Control::read("Forms.OptionButton.1", "OptionButton1", &hex("00023c004001c0800100000005000000010000800d00008006000080e20e00007b020000300071004f7074696f6e427574746f6e3100700047726f757058427500020c0034000000a500000000020000")).unwrap();
        assert_eq!((c.kind, c.checked, c.caption.as_str(), c.group.as_str()), (Kind::Radio, false, "OptionButton1", "GroupX"));
    }

    #[test]
    fn a_text_box_says_what_it_holds_and_whether_it_has_lines() {
        let c = Control::read("Forms.TextBox.1", "T", &hex("0002540007014082000000001b4880acffffff02000000022e00008000000002e809000024050000546869732069732061206d756c74696c696e65207465787420696e20616e20616374697665782074657874626f78000000020c000600000000000000a5000000")).unwrap();
        assert_eq!((c.kind, c.value.as_str(), c.multi_line, c.back), (Kind::Text, "This is a multiline text in an activex textbox", true, [255, 255, 255]));
        assert_eq!(c.size, 8.25);
    }

    #[test]
    fn a_buttons_words_describe_its_picture() {
        let c = Control::read("Forms.CommandButton.1", "Go", &hex("000224002800000014000080436c65617220616c6c20636865636b626f786573b00f000059030000000218007500000005000080e1000000b2020300417269616ca9ac08")).unwrap();
        assert_eq!((c.kind, c.caption.as_str(), c.font.as_str()), (Kind::Other, "Clear all checkboxes", "Arial"));
        let mut o = InlineObject::Image { media: "a".into(), w: 1.0, h: 1.0, alt: String::new(), float: Default::default(), crop: [0.0; 4], fx: Default::default(), ole: None };
        c.attach(&mut o);
        assert!(matches!(&o, InlineObject::Image { alt, .. } if alt == "Clear all checkboxes"));
        assert_eq!(Control::of(&o), None);
    }

    #[test]
    fn a_web_pages_list_keeps_its_choices_and_survives_the_model() {
        let html = "<SELECT NAME=\"court\">\r\n<OPTION VALUE=\"\">- All -\r\n<OPTION SELECTED VALUE=\"1\">Chambers &amp; more\r\n</SELECT>";
        let bytes: Vec<u8> = [0u8; 16].into_iter().chain(html.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let c = Control::read("{5512D122-5CC6-11CF-8D67-00AA00BDCE1D}", "x", &bytes).unwrap();
        assert_eq!((c.kind, c.name.as_str(), c.value.as_str(), c.drops), (Kind::List, "court", "Chambers & more", true));
        assert_eq!(c.choices, [("- All -".to_string(), String::new()), ("Chambers & more".to_string(), "1".to_string())]);
        let mut o = InlineObject::Image { media: "a".into(), w: 1.0, h: 1.0, alt: String::new(), float: Default::default(), crop: [0.0; 4], fx: Default::default(), ole: None };
        c.clone().attach(&mut o);
        assert_eq!(Control::of(&o), Some(c));
        assert_eq!(attrs(" TYPE=radio CHECKED NAME='q 1' VALUE=\"a>b\""), [("type", "radio"), ("checked", ""), ("name", "q 1"), ("value", "a>b")].map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn broken_bytes_give_the_kind_or_nothing() {
        for n in 0..40 {
            let bytes = vec![0xFF; n];
            for id in ["Forms.CheckBox.1", "Forms.CommandButton.1", "Forms.Label.1", "Forms.HTML:Text.1", "Other.Thing.1"] {
                let _ = Control::read(id, "", &bytes);
            }
        }
        assert_eq!(Control::read("Forms.CheckBox.1", "", &[]).unwrap().kind, Kind::Check);
    }
}
