//! What stands before the text of a rich text file: its fonts, colours, styles and lists, and how a
//! paragraph and its letters are set, written the way a .docx has it.

use std::collections::BTreeMap;

/// Settings by the name of their element in WordprocessingML, each as its whole element.
pub type Set = BTreeMap<&'static str, String>;

pub fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 32 && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// An element with one value.
pub fn el(name: &str, val: impl std::fmt::Display) -> String {
    format!(r#"<w:{name} w:val="{}"/>"#, escaped(&val.to_string()))
}

#[derive(Clone, Debug, Default)]
pub struct Font {
    pub name: String,
    pub alt: String,
    pub family: &'static str,
    pub charset: i32,
    pub page: Option<i32>,
}

impl Font {
    /// The code page its letters are in.
    pub fn code_page(&self) -> Option<i32> {
        self.page.filter(|p| *p > 0).or(match self.charset {
            0 => Some(1252),
            77 => Some(10000),
            128 => Some(932),
            129 => Some(949),
            134 => Some(936),
            136 => Some(950),
            161 => Some(1253),
            162 => Some(1254),
            163 => Some(1258),
            177 => Some(1255),
            178..=180 => Some(1256),
            186 => Some(1257),
            204 => Some(1251),
            222 => Some(874),
            238 => Some(1250),
            _ => None,
        })
    }
}

/// Letters in a code page of Windows as text.
pub fn decode(page: i32, bytes: &[u8]) -> String {
    let table = match page {
        874 => encoding_rs::WINDOWS_874,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        1253 => encoding_rs::WINDOWS_1253,
        1254 => encoding_rs::WINDOWS_1254,
        1255 => encoding_rs::WINDOWS_1255,
        1256 => encoding_rs::WINDOWS_1256,
        1257 => encoding_rs::WINDOWS_1257,
        1258 => encoding_rs::WINDOWS_1258,
        10000 => encoding_rs::MACINTOSH,
        65001 => encoding_rs::UTF_8,
        _ => encoding_rs::WINDOWS_1252,
    };
    table.decode_without_bom_handling(bytes).0.into_owned()
}

/// How letters are set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letters {
    pub set: Set,
    /// Fonts for western letters, East Asian ones and those written from right to left.
    pub fonts: [Option<i32>; 3],
    /// Languages of the same three, as Windows numbers them.
    pub langs: [Option<i32>; 3],
    pub style: Option<i32>,
    /// 1: put in with changes tracked, 2: taken out.
    pub change: u8,
    pub hidden: bool,
}

/// A paragraph's lines: side, kind, width, distance and colour, in the file's own words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub kind: &'static str,
    pub width: i32,
    pub space: i32,
    pub color: i32,
    pub shadow: bool,
}

impl Line {
    pub fn xml(&self, name: &str, colors: &[Option<[u8; 3]>]) -> String {
        if self.kind.is_empty() {
            return String::new();
        }
        let sz = (self.width as f32 * 0.4).round().max(if self.width > 0 { 1.0 } else { 0.0 });
        let shadow = if self.shadow { r#" w:shadow="1""# } else { "" };
        format!(r#"<w:{name} w:val="{}" w:sz="{sz}" w:space="{}" w:color="{}"{shadow}/>"#, self.kind, (self.space as f32 / 20.0).round(), color(colors, self.color))
    }
}

/// Colour `n` of the file as in a .docx.
pub fn color(colors: &[Option<[u8; 3]>], n: i32) -> String {
    match usize::try_from(n).ok().and_then(|n| colors.get(n)).copied().flatten() {
        Some([r, g, b]) => format!("{r:02X}{g:02X}{b:02X}"),
        None => "auto".into(),
    }
}

/// How a paragraph is set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Para {
    pub set: Set,
    pub ind: BTreeMap<&'static str, i32>,
    pub spacing: BTreeMap<&'static str, i32>,
    /// Lines so many twentieths of a point high: more than 0 at least, less exactly; or (`multiple`)
    /// so many 240ths of a line.
    pub line: Option<i32>,
    pub multiple: bool,
    /// Place, kind and what fills the way there.
    pub tabs: Vec<(i32, &'static str, &'static str)>,
    pub lines: BTreeMap<&'static str, Line>,
    pub shade: Shade,
    pub frame: BTreeMap<&'static str, String>,
    pub style: i32,
    pub list: Option<(i32, i32)>,
    pub in_table: bool,
    pub deep: usize,
}

/// A pattern (hundredths of a per cent, or its name) and its two colours.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shade {
    pub share: i32,
    pub pattern: &'static str,
    pub fore: Option<i32>,
    pub back: Option<i32>,
}

impl Shade {
    pub fn xml(&self, colors: &[Option<[u8; 3]>]) -> Option<String> {
        if *self == Shade::default() {
            return None;
        }
        let of = |c: Option<i32>| c.map_or("auto".to_string(), |c| color(colors, c));
        let val = match (self.pattern, self.share) {
            ("", s) if s >= 10_000 => "solid".to_string(),
            ("", s) if s > 0 => format!("pct{}", ((s as f32 / 250.0).round() * 2.5).floor().clamp(5.0, 95.0)),
            ("", _) => "clear".to_string(),
            (p, _) => p.to_string(),
        };
        Some(format!(r#"<w:shd w:val="{val}" w:color="{}" w:fill="{}"/>"#, of(self.fore), of(self.back)))
    }
}

/// What the tables of the file say.
#[derive(Default)]
pub struct Tables {
    pub fonts: BTreeMap<i32, Font>,
    pub colors: Vec<Option<[u8; 3]>>,
    pub styles: BTreeMap<(u8, i32), Style>,
}

/// A style: its kind is 0 for paragraphs, 1 for letters.
#[derive(Clone, Debug, Default)]
pub struct Style {
    pub name: String,
    pub based: Option<i32>,
    pub next: Option<i32>,
    pub letters: Letters,
    pub para: Para,
}

impl Tables {
    fn font(&self, n: i32) -> String {
        self.fonts.get(&n).map(|f| f.name.clone()).unwrap_or_default()
    }

    /// The settings of letters as elements.
    pub fn letters(&self, l: &Letters) -> Set {
        let mut set = l.set.clone();
        if l.fonts != [None; 3] {
            let mut x = String::from("<w:rFonts");
            for (names, n) in [(&["ascii", "hAnsi"][..], l.fonts[0]), (&["eastAsia"], l.fonts[1]), (&["cs"], l.fonts[2])] {
                if let Some(f) = n.map(|n| self.font(n)).filter(|f| !f.is_empty()) {
                    for name in names {
                        x.push_str(&format!(r#" w:{name}="{}""#, escaped(&f)));
                    }
                }
            }
            set.insert("rFonts", x + "/>");
        }
        if l.langs != [None; 3] {
            let mut x = String::from("<w:lang");
            for (name, n) in [("val", l.langs[0]), ("eastAsia", l.langs[1]), ("bidi", l.langs[2])] {
                if let Some(tag) = n.and_then(super::langs::tag) {
                    x.push_str(&format!(r#" w:{name}="{tag}""#));
                }
            }
            set.insert("lang", x + "/>");
        }
        if l.hidden {
            set.insert("vanish", "<w:vanish/>".into());
        }
        set
    }

    /// The settings of a paragraph as elements, without its tab stops.
    pub fn para(&self, p: &Para) -> Set {
        let mut set = p.set.clone();
        let attrs = |m: &BTreeMap<&'static str, i32>| m.iter().map(|(k, v)| format!(r#" w:{k}="{v}""#)).collect::<String>();
        if !p.ind.is_empty() {
            let mut ind = p.ind.clone();
            if let Some(first) = ind.get("firstLine").copied().filter(|v| *v < 0) {
                ind.remove("firstLine");
                ind.insert("hanging", -first);
            }
            set.insert("ind", format!("<w:ind{}/>", attrs(&ind)));
        }
        if !p.spacing.is_empty() || p.line.is_some() {
            let line = match p.line {
                Some(v) if p.multiple => format!(r#" w:line="{v}" w:lineRule="auto""#),
                Some(v) if v < 0 => format!(r#" w:line="{}" w:lineRule="exact""#, v.saturating_neg()),
                Some(v) if v > 0 => format!(r#" w:line="{v}" w:lineRule="atLeast""#),
                _ => String::new(),
            };
            set.insert("spacing", format!("<w:spacing{}{line}/>", attrs(&p.spacing)));
        }
        // In a paragraph from right to left a .docx has the beginning on its right.
        if set.contains_key("bidi") {
            if let Some(jc) = set.get_mut("jc") {
                *jc = match jc.contains("left") {
                    true => jc.replace("left", "right"),
                    false => jc.replace("right", "left"),
                };
            }
        }
        let lines: String = ["top", "left", "bottom", "right", "between", "bar"].iter().filter_map(|s| Some(p.lines.get(s)?.xml(s, &self.colors))).collect();
        if !lines.is_empty() {
            set.insert("pBdr", format!("<w:pBdr>{lines}</w:pBdr>"));
        }
        if let Some(s) = p.shade.xml(&self.colors) {
            set.insert("shd", s);
        }
        if !p.frame.is_empty() {
            let mut frame = p.frame.clone();
            frame.entry("hAnchor").or_insert("text".into());
            frame.entry("vAnchor").or_insert("margin".into());
            set.insert("framePr", format!("<w:framePr{}/>", frame.iter().map(|(k, v)| format!(r#" w:{k}="{v}""#)).collect::<String>()));
        }
        set
    }

    /// The tab stops of `p` that a paragraph set as `base` hasn't, and those it has to give up.
    pub fn tabs(p: &Para, base: &Para) -> String {
        let gone = base.tabs.iter().filter(|t| !p.tabs.iter().any(|o| o.0 == t.0)).map(|t| format!(r#"<w:tab w:val="clear" w:pos="{}"/>"#, t.0));
        let own = p.tabs.iter().filter(|t| !base.tabs.contains(t));
        let own = own.map(|(at, kind, fill)| format!(r#"<w:tab w:val="{kind}"{} w:pos="{at}"/>"#, if fill.is_empty() { String::new() } else { format!(r#" w:leader="{fill}""#) }));
        let all: String = gone.chain(own).collect();
        if all.is_empty() { all } else { format!("<w:tabs>{all}</w:tabs>") }
    }

    pub fn style(&self, kind: u8, n: i32) -> Option<&Style> {
        self.styles.get(&(kind, n))
    }
}

/// The elements of `set` that something set as `base` needs to be the same: those that differ, and what
/// each that only `base` has is without it.
pub fn apart(set: &Set, base: &Set) -> String {
    let mut out: String = set.iter().filter(|(k, v)| base.get(*k) != Some(v)).map(|(_, v)| v.as_str()).collect();
    for k in base.keys().filter(|k| !set.contains_key(*k)) {
        out.push_str(&match *k {
            "sz" | "szCs" => el(k, 24),
            "color" => el(k, "auto"),
            "u" | "highlight" | "em" | "effect" => el(k, "none"),
            "vertAlign" => el(k, "baseline"),
            "textAlignment" => el(k, "auto"),
            "position" | "kern" => el(k, 0),
            "w" => el(k, 100),
            "jc" => el(k, "left"),
            "outlineLvl" => el(k, 9),
            "ind" => r#"<w:ind w:left="0" w:right="0" w:firstLine="0"/>"#.into(),
            // Between lines and paragraphs, or between letters.
            "spacing" if !base[k].contains("w:val") => r#"<w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/>"#.into(),
            "spacing" => el(k, 0),
            "shd" => r#"<w:shd w:val="clear" w:color="auto" w:fill="auto"/>"#.into(),
            "bdr" => r#"<w:bdr w:val="nil"/>"#.into(),
            "pBdr" => ["top", "left", "bottom", "right"].iter().fold(String::from("<w:pBdr>"), |s, n| s + &format!(r#"<w:{n} w:val="nil"/>"#)) + "</w:pBdr>",
            "rFonts" | "lang" | "framePr" => String::new(),
            _ => el(k, 0),
        });
    }
    out
}
