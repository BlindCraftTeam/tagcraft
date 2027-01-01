//! Rich text files (`.rtf`, and the many `.doc` files that hold rich text) written over as the parts
//! of a .docx, which Word's own words for the same things make possible: nearly every control word
//! has its element. The reader of .docx files and the layout then treat them as any Word file.
//!
//! From Microsoft's Rich Text Format Specification 1.9.1.

mod package;
mod shapes;
mod story;
mod tables;
mod words;
#[cfg(test)]
mod tests;

use shapes::Shape;
use std::collections::BTreeMap;
use story::{RowDef, Story, hex};
use tables::{Font, Letters, Line, Para, Style, Tables, decode, el, escaped};

mod langs {
    /// The name of a language by its number in Windows.
    pub fn tag(n: i32) -> Option<String> {
        craft_doc_binary::language(u16::try_from(n).ok()?)
    }
}

/// Deepest groups followed.
const DEEPEST: usize = 600;
/// Most bytes of a picture.
const MOST_PICTURE: usize = 256 << 20;

/// Where what is being read goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dest {
    /// The text of the story on top.
    Text,
    Skip,
    Fonts,
    /// A font's other name.
    FontAlt,
    Colors,
    Styles,
    Lists,
    LevelText,
    LevelNumbers,
    Overrides,
    /// A field's instruction.
    Instruction,
    /// Words kept for what the group they are in is about.
    Words,
    Picture,
    FormField,
    ShapeInst,
    Formula,
    /// An object of another program: its picture is read, and what a form's control holds.
    Object,
    ObjectData,
    /// About the document: its title and author.
    Info,
    /// Numbers and bullets as Word 6 kept them.
    OldList,
    /// Pictures lists have as bullets.
    ListPicture,
    /// What stands behind every page.
    Background,
}

/// What to do when a group ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Nothing,
    Font,
    Style,
    List,
    Level,
    Override,
    Header(&'static str, &'static str),
    Note,
    Field,
    Info(&'static str),
    Mark(bool),
    Picture,
    FormField,
    Form(&'static str),
    Shape,
    ShapeName,
    ShapeValue,
    ShapeText,
    Prop,
    OldList,
    OldText(bool),
    /// A row of a table inside another.
    Nested,
    Formula,
    FormulaPart,
}

/// What a group gives back when it ends.
#[derive(Clone)]
struct State {
    dest: Dest,
    end: End,
    letters: Letters,
    para: Para,
    /// Letters after `\uN` that stand for it where it isn't known.
    skip: usize,
    /// Which letters the next font is for: 0 western, 1 East Asian; and whether settings are for
    /// letters from right to left.
    kind: Option<usize>,
    rtl: bool,
    in_formula_value: bool,
    /// The font last named, whose letters the file's bytes are.
    font_now: Option<i32>,
}

/// What a line set now is round.
#[derive(Clone, Copy, PartialEq)]
enum Round {
    Para(&'static str),
    Box,
    Letters,
    Cell(&'static str),
    Row(&'static str),
    Page(&'static str),
    None,
}

#[derive(Clone, Default)]
struct Level {
    format: i32,
    jc: i32,
    follow: i32,
    start: i32,
    legal: bool,
    no_restart: bool,
    old: Option<(i32, i32)>,
    text: String,
    letters: Letters,
    para: Para,
    picture: Option<i32>,
}

#[derive(Clone, Default)]
struct List {
    id: i32,
    levels: Vec<Level>,
    simple: bool,
}

#[derive(Clone, Default)]
struct Override {
    list: i32,
    n: i32,
    starts: Vec<(usize, i32)>,
    level: usize,
    levels: Vec<(usize, Level)>,
}

#[derive(Default)]
struct Picture {
    kind: &'static str,
    size: (i32, i32),
    goal: (i32, i32),
    scale: (i32, i32),
    crop: [i32; 4],
    half: Option<u8>,
    data: Vec<u8>,
    alt: String,
    /// The line around it, as DrawingML says it.
    line: String,
}

/// A section's settings.
#[derive(Clone, Default)]
struct Section {
    set: BTreeMap<&'static str, i32>,
    start: &'static str,
    cols: Vec<(i32, i32)>,
    col: usize,
    title: bool,
    parts: BTreeMap<(&'static str, &'static str), String>,
    page_lines: BTreeMap<&'static str, Line>,
    lines_from_page: bool,
    lines_on: i32,
    note_set: BTreeMap<&'static str, String>,
    end_set: BTreeMap<&'static str, String>,
    grid: &'static str,
}

#[derive(Default)]
struct Form {
    kind: i32,
    name: String,
    default: String,
    status: String,
    help: String,
    items: Vec<String>,
    /// How it is filled in, how it was meant, its longest text and its size.
    result: Option<i32>,
    given: Option<i32>,
    longest: i32,
    size: Option<i32>,
    calc: bool,
    locked: bool,
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    states: Vec<State>,
    s: State,
    /// Letters in the file's code pages not yet made into text, and which page they are in.
    raw: Vec<u8>,
    raw_page: i32,
    /// The first half of a character outside the first 65536.
    half: Option<u16>,
    /// How many letters still stand for a `\uN` before.
    left: usize,
    ansi: i32,
    plain_font: Option<i32>,
    plain_lang: Option<i32>,
    /// How often the file says each language, of its text or of paragraphs without any.
    langs_said: BTreeMap<i32, usize>,
    t: Tables,
    stories: Vec<Story>,
    words: Vec<String>,
    font: (i32, Font),
    style: (u8, i32, Style),
    lists: Vec<List>,
    level: Level,
    level_bytes: Vec<u32>,
    overrides: Vec<Override>,
    over: Override,
    fields: Vec<(usize, bool)>,
    form: Form,
    row: RowDef,
    row_before: RowDef,
    rows: Vec<RowDef>,
    round: Round,
    color: [i32; 3],
    section: Section,
    /// The page as the whole document has it.
    page: BTreeMap<&'static str, i32>,
    settings: BTreeMap<&'static str, String>,
    compat: Vec<String>,
    notes: Vec<(bool, String)>,
    note_end: bool,
    headers: Vec<(&'static str, String)>,
    info: BTreeMap<&'static str, String>,
    images: Vec<(String, Vec<u8>)>,
    picture: Picture,
    list_pictures: Vec<String>,
    marks: Vec<String>,
    shapes: Vec<Shape>,
    old: OldList,
    olds: Vec<OldList>,
    old_last: Option<usize>,
    formula: Vec<(String, String)>,
    objects: u32,
    /// The object being read, and the controls met: their class, their name and all they keep.
    object: Picture,
    controls: Vec<(String, Vec<u8>)>,
    /// How many groups are open round a table of fonts or styles.
    table_depth: usize,
    /// What the next tab stop is, and what fills the way to it.
    tab: (&'static str, &'static str),
    widows: bool,
    background: Option<(String, String)>,
    /// Whether a note's own number has just been set.
    auto_mark: bool,
    note_set: BTreeMap<&'static str, String>,
    end_set: BTreeMap<&'static str, String>,
}

/// Numbers and bullets as Word 6 kept them (`\pn`).
#[derive(Clone, Default, PartialEq)]
struct OldList {
    format: i32,
    before: String,
    after: String,
    start: i32,
    bullet: bool,
    level: i32,
    font: Option<i32>,
}

fn on(p: Option<i32>) -> bool {
    p != Some(0)
}

/// Whether `bytes` are a rich text file.
pub fn is_rtf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"{\\rt")
}

/// The .docx of a rich text file.
pub fn to_docx(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if !is_rtf(bytes) {
        return Err("The file is not rich text.".into());
    }
    let mut r = Reader::new(bytes);
    r.run();
    Ok(r.package())
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Reader<'a> {
        let s = State { dest: Dest::Text, end: End::Nothing, letters: Letters::default(), para: Para::default(), skip: 1, kind: None, rtl: false, in_formula_value: false, font_now: None };
        Reader {
            b,
            at: 0,
            states: Vec::new(),
            s,
            raw: Vec::new(),
            raw_page: 1252,
            half: None,
            left: 0,
            ansi: 1252,
            plain_font: None,
            plain_lang: None,
            langs_said: BTreeMap::new(),
            t: Tables::default(),
            stories: vec![Story::default()],
            words: Vec::new(),
            font: Default::default(),
            style: Default::default(),
            lists: Vec::new(),
            level: Level::default(),
            level_bytes: Vec::new(),
            overrides: Vec::new(),
            over: Override::default(),
            fields: Vec::new(),
            form: Form::default(),
            row: RowDef::default(),
            row_before: RowDef::default(),
            rows: Vec::new(),
            round: Round::None,
            color: [-1; 3],
            section: Section::default(),
            page: BTreeMap::new(),
            settings: BTreeMap::new(),
            compat: Vec::new(),
            notes: Vec::new(),
            note_end: false,
            headers: Vec::new(),
            info: BTreeMap::new(),
            images: Vec::new(),
            picture: Picture::default(),
            list_pictures: Vec::new(),
            marks: Vec::new(),
            shapes: Vec::new(),
            old: OldList::default(),
            olds: Vec::new(),
            old_last: None,
            formula: Vec::new(),
            objects: 0,
            object: Picture::default(),
            controls: Vec::new(),
            table_depth: 0,
            tab: ("left", ""),
            widows: false,
            background: None,
            auto_mark: false,
            note_set: BTreeMap::new(),
            end_set: BTreeMap::new(),
        }
    }

    fn run(&mut self) {
        while let Some(&c) = self.b.get(self.at) {
            self.at += 1;
            match c {
                b'{' => self.open(),
                b'}' => {
                    if !self.close() {
                        break;
                    }
                }
                b'\\' => self.control(),
                b'\r' | b'\n' | 0 => {}
                _ => {
                    self.byte(c);
                    // The second half of a letter of two bytes can look like one of the file's own signs.
                    if c > 127 && self.halved() {
                        if let Some(d @ (b'{' | b'}')) = self.b.get(self.at) {
                            self.at += 1;
                            self.raw.push(*d);
                        }
                    }
                }
            }
        }
        while self.close() {}
        self.flush();
    }

    fn open(&mut self) {
        self.flush();
        self.left = 0;
        if self.states.len() >= DEEPEST {
            // Too deep to be a document: the group is passed over.
            let mut deep = 1;
            while let (Some(&c), true) = (self.b.get(self.at), deep > 0) {
                self.at += 1;
                match c {
                    b'{' => deep += 1,
                    b'}' => deep -= 1,
                    b'\\' => self.at += 1,
                    _ => {}
                }
            }
            return;
        }
        self.states.push(self.s.clone());
        self.s.end = End::Nothing;
        self.s.in_formula_value = false;
        // Each group in a table of fonts or styles is one of them.
        if self.states.len() == self.table_depth + 1 {
            match self.s.dest {
                Dest::Fonts => self.s.end = End::Font,
                Dest::Styles => {
                    self.s.end = End::Style;
                    self.s.letters = Letters::default();
                    self.s.para = Para::default();
                    self.style = Default::default();
                }
                _ => {}
            }
        }
        // A group of a destination that isn't known is passed over when it says it may be.
        let rest = &self.b[self.at..];
        let lead = rest.iter().take_while(|c| c.is_ascii_whitespace()).count();
        if rest[lead..].starts_with(b"\\*") {
            self.at += lead + 2;
            let word = self.b[self.at..].iter().skip_while(|c| c.is_ascii_whitespace()).skip(1).take_while(|c| c.is_ascii_alphabetic()).copied().collect::<Vec<u8>>();
            if !self.known(&word) {
                self.s.dest = Dest::Skip;
            }
        }
    }

    /// Whether a destination marked as one that may be passed over is read here.
    fn known(&self, word: &[u8]) -> bool {
        const KNOWN: [&str; 41] = [
            "cs", "objdata", "ts", "tsrowd", "falt", "listtable", "listoverridetable", "listpicture", "fldinst", "ffname", "ffdeftext", "ffstattext", "ffhelptext", "ffl", "formfield", "bkmkstart", "bkmkend", "shppict", "shpinst", "nesttableprops", "pn",
            "ud", "moMath", "moMathPara", "background", "picprop", "do", "footnote", "shp", "shpgrp", "shptxt", "sn", "sv", "sp", "header", "footer", "field", "fldrslt", "pict", "pntxtb", "pntxta",
        ];
        let w = std::str::from_utf8(word).unwrap_or("");
        KNOWN.contains(&w) || (w.starts_with('m') && self.s.dest == Dest::Formula)
    }

    /// What the numbers read now belong to: a picture, or a control's own data (nothing else's is kept).
    fn dots_of(&mut self) -> Option<&mut Picture> {
        match self.s.dest {
            Dest::Picture => Some(&mut self.picture),
            Dest::ObjectData => Some(&mut self.object).filter(|o| o.kind == "ocx"),
            _ => None,
        }
    }

    /// Ends a group; `false` when none was open.
    fn close(&mut self) -> bool {
        self.flush();
        self.left = 0;
        let Some(before) = self.states.pop() else { return false };
        let was = std::mem::replace(&mut self.s, before);
        self.ended(was);
        true
    }

    fn control(&mut self) {
        let Some(&c) = self.b.get(self.at) else { return };
        if !c.is_ascii_alphabetic() {
            self.at += 1;
            self.symbol(c);
            return;
        }
        let from = self.at;
        while self.b.get(self.at).is_some_and(u8::is_ascii_alphabetic) && self.at - from < 40 {
            self.at += 1;
        }
        let word = std::str::from_utf8(&self.b[from..self.at]).unwrap_or("");
        let neg = self.b.get(self.at) == Some(&b'-') && self.b.get(self.at + 1).is_some_and(u8::is_ascii_digit);
        let digits = self.at + usize::from(neg);
        let mut end = digits;
        while self.b.get(end).is_some_and(u8::is_ascii_digit) && end - digits < 12 {
            end += 1;
        }
        let n = std::str::from_utf8(&self.b[digits..end]).ok().and_then(|d| d.parse::<i64>().ok());
        let n = n.map(|v| if neg { -v } else { v }.clamp(i64::from(i32::MIN) + 1, i64::from(i32::MAX)) as i32);
        if n.is_some() {
            self.at = end;
        }
        if self.b.get(self.at) == Some(&b' ') {
            self.at += 1;
        }
        if word == "bin" {
            let len = usize::try_from(n.unwrap_or(0)).unwrap_or(0).min(self.b.len() - self.at);
            let data = &self.b[self.at..self.at + len];
            self.at += len;
            if let Some(p) = self.dots_of().filter(|p| p.data.len() + len <= MOST_PICTURE) {
                p.data.extend_from_slice(data);
            }
            return;
        }
        if word == "u" {
            self.unicode(n.unwrap_or(0));
            return;
        }
        if self.left > 0 {
            self.left -= 1;
            return;
        }
        self.flush();
        self.word(word, n);
    }

    fn symbol(&mut self, c: u8) {
        if c == b'\'' {
            let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
            if let (Some(a), Some(b)) = (hex(self.b.get(self.at)), hex(self.b.get(self.at + 1))) {
                self.at += 2;
                self.byte((a * 16 + b) as u8);
            }
            return;
        }
        if matches!(c, b'\\' | b'{' | b'}') {
            self.byte(c);
            return;
        }
        if self.left > 0 {
            self.left -= 1;
            return;
        }
        self.flush();
        match c {
            b'~' => self.say("\u{A0}"),
            b'-' => self.put("<w:softHyphen/>"),
            b'_' => self.put("<w:noBreakHyphen/>"),
            b'\r' | b'\n' => self.word("par", None),
            b'\t' => self.word("tab", None),
            _ => {}
        }
    }

    /// The code page of the letters read now.
    fn page_now(&self) -> i32 {
        if self.s.dest == Dest::LevelText {
            return self.ansi;
        }
        if matches!(self.s.dest, Dest::Fonts | Dest::FontAlt) {
            return self.font.1.code_page().filter(|_| self.font.1.charset > 1).unwrap_or(self.ansi);
        }
        self.s.font_now.or(self.plain_font).and_then(|n| self.t.fonts.get(&n)).and_then(Font::code_page).unwrap_or(self.ansi)
    }

    fn byte(&mut self, c: u8) {
        if self.left > 0 {
            self.left -= 1;
            return;
        }
        match self.s.dest {
            Dest::Skip => {}
            Dest::Picture | Dest::ObjectData => {
                if let (Some(d), Some(p)) = ((c as char).to_digit(16), self.dots_of()) {
                    match p.half.take() {
                        Some(h) if p.data.len() < MOST_PICTURE => p.data.push(h << 4 | d as u8),
                        Some(_) => {}
                        None => p.half = Some(d as u8),
                    }
                }
            }
            Dest::LevelText if c < 32 => {
                self.flush();
                self.level_bytes.push(u32::from(c));
            }
            _ => {
                if self.raw.is_empty() {
                    self.raw_page = self.page_now();
                }
                self.raw.push(c);
            }
        }
    }

    /// Whether the bytes gathered end in the first half of a letter.
    fn halved(&self) -> bool {
        let first = |b: u8| match self.raw_page {
            932 => matches!(b, 0x81..=0x9F | 0xE0..=0xFC),
            936 | 949 | 950 => b > 0x80,
            _ => false,
        };
        self.raw.iter().fold(false, |open, b| !open && first(*b))
    }

    fn unicode(&mut self, n: i32) {
        // A letter of a pair in a code page is whole before one given by its number.
        self.flush_bytes();
        self.left = self.s.skip;
        let u = n as u16;
        if self.s.dest == Dest::LevelText {
            self.level_bytes.push(u32::from(u));
            return;
        }
        match (self.half.take(), u) {
            (_, 0xD800..=0xDBFF) => self.half = Some(u),
            (Some(h), 0xDC00..=0xDFFF) => {
                if let Some(Ok(c)) = char::decode_utf16([h, u]).next() {
                    self.say(&c.to_string());
                }
            }
            (_, 0xF000..=0xF0FF) => self.sign(u),
            _ => {
                if let Some(c) = char::from_u32(u32::from(u)).filter(|c| *c >= ' ') {
                    self.say(&c.to_string());
                }
            }
        }
    }

    fn flush(&mut self) {
        self.flush_bytes();
    }

    fn flush_bytes(&mut self) {
        if self.raw.is_empty() {
            return;
        }
        let raw = std::mem::take(&mut self.raw);
        if self.s.dest == Dest::LevelText {
            let text = decode(self.raw_page, &raw);
            self.level_bytes.extend(text.chars().map(u32::from));
            return;
        }
        // Letters of a font of signs are its signs.
        if self.s.dest == Dest::Text && self.signs().is_some() {
            for b in raw {
                self.sign(0xF000 + u16::from(b));
            }
            return;
        }
        let text = decode(self.raw_page, &raw);
        self.say(&text);
    }

    /// The font of signs the letters are in now.
    fn signs(&self) -> Option<&Font> {
        let n = self.s.font_now.or(self.plain_font)?;
        self.t.fonts.get(&n).filter(|f| f.charset == 2)
    }

    fn sign(&mut self, code: u16) {
        match self.signs().map(|f| f.name.clone()) {
            Some(name) if self.s.dest == Dest::Text => {
                if code == 0xF020 {
                    self.say(" ");
                } else {
                    self.put(&format!(r#"<w:sym w:font="{}" w:char="{code:04X}"/>"#, escaped(&name)));
                }
            }
            _ => {
                if let Some(c) = char::from_u32(u32::from(code)) {
                    self.say(&c.to_string());
                }
            }
        }
    }

    fn say(&mut self, s: &str) {
        match self.s.dest {
            Dest::Text => {
                if let Some(story) = self.stories.last_mut() {
                    story.say(s, &self.s.letters, &self.s.para, &self.t);
                }
            }
            Dest::Instruction => self.put(&format!(r#"<w:instrText xml:space="preserve">{}</w:instrText>"#, escaped(s))),
            Dest::Fonts => self.font.1.name.push_str(s),
            Dest::FontAlt => self.font.1.alt.push_str(s),
            Dest::Colors => {
                for _ in s.matches(';') {
                    let given = std::mem::replace(&mut self.color, [-1; 3]);
                    let c = given.map(|v| v.clamp(0, 255) as u8);
                    self.t.colors.push(if given == [-1; 3] { None } else { Some(c) });
                }
            }
            Dest::Styles => self.style.2.name.push_str(s),
            Dest::Words | Dest::Formula => {
                if let Some(w) = self.words.last_mut() {
                    w.push_str(s);
                } else if let (Dest::Formula, Some(f)) = (self.s.dest, self.formula.last_mut()) {
                    f.1.push_str(&escaped(s));
                }
            }
            Dest::LevelText => self.level_bytes.extend(s.chars().map(u32::from)),
            _ => {}
        }
    }

    /// A run holding `xml`.
    fn put(&mut self, xml: &str) {
        if matches!(self.s.dest, Dest::Text | Dest::Instruction) {
            if let Some(story) = self.stories.last_mut() {
                story.put(xml, &self.s.letters, &self.s.para, &self.t);
            }
        } else if self.s.dest == Dest::Words && xml.contains("noBreakHyphen") {
            self.say("-");
        }
    }

    fn between(&mut self, xml: &str) {
        if let Some(story) = self.stories.last_mut() {
            story.between(xml, &self.s.para, &self.t);
        }
    }

    /// Takes the words of a group of their own from now on.
    fn capture(&mut self, end: End) {
        self.words.push(String::new());
        self.s.dest = Dest::Words;
        self.s.end = end;
    }

    /// Starts a story of its own in this group.
    fn begin_story(&mut self, end: End) {
        self.stories.push(Story::default());
        self.rows.push(std::mem::take(&mut self.row));
        self.s.dest = Dest::Text;
        self.s.end = end;
        self.s.para = Para::default();
        self.s.letters = Letters::default();
    }

    fn end_story(&mut self, was: &State) -> String {
        self.row = self.rows.pop().unwrap_or_default();
        match self.stories.pop() {
            Some(s) => s.done(&was.para, &was.letters, &self.t),
            None => String::new(),
        }
    }

    /// Finishes what the group with state `was` was about.
    fn ended(&mut self, was: State) {
        match was.end {
            End::Nothing => {
                match was.dest {
                    Dest::Fonts if self.states.len() < self.table_depth && !self.font.1.name.is_empty() => self.keep_font(),
                    Dest::LevelText if self.s.dest != Dest::LevelText => self.level.text = level_text(&std::mem::take(&mut self.level_bytes)),
                    _ => {}
                }
            }
            End::Font => self.keep_font(),
            End::Style => {
                let (kind, n, mut st) = std::mem::take(&mut self.style);
                st.name = st.name.trim_end_matches(';').trim().to_string();
                st.letters = Letters { style: None, ..was.letters };
                st.para = was.para;
                if kind < 2 && !(kind == 1 && st.name.is_empty()) {
                    self.t.styles.insert((kind, n), st);
                }
            }
            End::List => {}
            End::Level => {
                let mut level = std::mem::take(&mut self.level);
                level.letters = was.letters;
                level.para = was.para;
                if self.s.dest == Dest::Overrides {
                    self.over.levels.push((self.over.level.saturating_sub(1).min(8), level));
                } else if let Some(l) = self.lists.last_mut().filter(|l| l.levels.len() < 9) {
                    l.levels.push(level);
                }
            }
            End::Override => {
                let o = std::mem::take(&mut self.over);
                self.overrides.push(o);
            }
            End::Header(kind, which) => {
                let xml = self.end_story(&was);
                self.headers.push((kind, xml));
                self.section.parts.insert((kind, which), format!("part{}", self.headers.len()));
            }
            End::Note => {
                let xml = self.end_story(&was);
                self.notes.push((self.note_end, xml));
                let kind = if self.note_end { "endnoteReference" } else { "footnoteReference" };
                let n = self.notes.len();
                // Without a number of its own before it, a note has the mark that was written there.
                if std::mem::take(&mut self.auto_mark) {
                    self.put(&format!(r#"<w:{kind} w:id="{n}"/>"#));
                } else {
                    let mark = self.stories.last_mut().map(|s| s.own_mark(&self.s.letters)).unwrap_or_default();
                    self.put(&format!(r#"<w:{kind} w:customMarkFollows="1" w:id="{n}"/><w:t>{}</w:t>"#, escaped(&mark)));
                }
            }
            End::Field => {
                if let Some((_, opened)) = self.fields.pop() {
                    if opened {
                        self.put(r#"<w:fldChar w:fldCharType="end"/>"#);
                    }
                }
            }
            End::Info(name) => {
                let w = self.words.pop().unwrap_or_default();
                self.info.insert(name, w);
            }
            End::Mark(start) => {
                let name = self.words.pop().unwrap_or_default().trim().to_string();
                let known = self.marks.iter().position(|m| *m == name);
                if start && known.is_none() && !name.is_empty() {
                    self.marks.push(name.clone());
                    let id = self.marks.len();
                    self.between(&format!(r#"<w:bookmarkStart w:id="{id}" w:name="{}"/>"#, escaped(&name)));
                } else if let (false, Some(k)) = (start, known) {
                    self.between(&format!(r#"<w:bookmarkEnd w:id="{}"/>"#, k + 1));
                }
            }
            End::Picture => {
                let p = std::mem::take(&mut self.picture);
                self.end_picture(p);
            }
            End::FormField => {
                let form = std::mem::take(&mut self.form);
                if let (Some((at, _)), Some(story)) = (self.fields.last().copied(), self.stories.last_mut()) {
                    // Inside the run that begins the field, before its end.
                    let xml = form.xml();
                    story.insert(at, &xml);
                }
            }
            End::Form(what) => {
                let w = self.words.pop().unwrap_or_default();
                match what {
                    "name" => self.form.name = w,
                    "default" => self.form.default = w,
                    "status" => self.form.status = w,
                    "help" => self.form.help = w,
                    _ => self.form.items.push(w),
                }
            }
            End::Shape => {
                if let Some(shape) = self.shapes.pop() {
                    self.end_shape(shape);
                }
            }
            End::ShapeName => {
                let w = self.words.pop().unwrap_or_default();
                if let Some(s) = self.shapes.last_mut() {
                    s.name = w.trim().to_string();
                }
            }
            End::ShapeValue => {
                let w = self.words.pop().unwrap_or_default();
                if let Some(s) = self.shapes.last_mut() {
                    let name = std::mem::take(&mut s.name);
                    s.set.insert(name, w);
                } else if let Some(p) = self.words.last_mut().filter(|_| self.s.dest == Dest::Words) {
                    p.push_str(&w);
                }
            }
            End::ShapeText => {
                let xml = self.end_story(&was);
                if let Some(s) = self.shapes.last_mut() {
                    s.text = Some(xml);
                }
            }
            End::Prop => {
                // A picture's own settings: its description among them.
                if let Some(s) = self.shapes.pop() {
                    self.picture.alt = s.set.get("wzDescription").cloned().unwrap_or_default();
                    self.picture.line = s.frame();
                }
            }
            End::OldList => {
                let old = std::mem::take(&mut self.old);
                self.begin_old_list(old);
            }
            End::OldText(before) => {
                let w = self.words.pop().unwrap_or_default();
                if before { self.old.before = w } else { self.old.after = w }
            }
            End::Nested => self.row = self.rows.pop().unwrap_or_default(),
            End::Formula => {
                if let Some((name, xml)) = self.formula.pop() {
                    let xml = format!("<m:{name}>{xml}</m:{name}>");
                    match self.formula.last_mut() {
                        Some(up) => up.1.push_str(&xml),
                        None => self.between(&xml),
                    }
                }
            }
            End::FormulaPart => {
                if let Some((name, inner)) = self.formula.pop() {
                    let xml = if was.in_formula_value {
                        let v = self.words.pop().unwrap_or_default();
                        format!(r#"<m:{name} m:val="{}"/>"#, escaped(v.trim()))
                    } else if let Some(kind) = name.strip_prefix('r').filter(|k| k.is_empty() || k.starts_with('>')) {
                        let kind = kind.strip_prefix('>').map(|k| format!(r#"<m:rPr><m:sty m:val="{k}"/></m:rPr>"#)).unwrap_or_default();
                        format!(r#"<m:r>{kind}<m:t xml:space="preserve">{inner}</m:t></m:r>"#)
                    } else {
                        format!("<m:{name}>{inner}</m:{name}>")
                    };
                    if let Some(up) = self.formula.last_mut() {
                        up.1.push_str(&xml);
                    }
                }
            }
        }
    }

    fn keep_font(&mut self) {
        let (n, mut f) = std::mem::take(&mut self.font);
        f.name = f.name.trim_end_matches(';').trim().to_string();
        f.alt = f.alt.trim_end_matches(';').trim().to_string();
        if !f.name.is_empty() {
            self.t.fonts.insert(n, f);
        }
    }

    /// A paragraph with a number or bullet of Word 6: a list of its own kind goes on while the
    /// paragraphs are of that kind.
    fn begin_old_list(&mut self, old: OldList) {
        if old.format < 0 && !old.bullet {
            return;
        }
        let known = self.old_last.filter(|k| self.olds.get(*k) == Some(&old));
        let k = known.unwrap_or_else(|| {
            self.olds.push(old);
            self.olds.len() - 1
        });
        self.old_last = Some(k);
        self.s.para.list = Some((OLD_LISTS + k as i32, 0));
    }

    fn deep(&self) -> usize {
        self.s.para.deep.max(1)
    }

    fn end_para(&mut self, more: &str) {
        if self.s.dest != Dest::Text {
            return;
        }
        if self.s.para.list.is_none_or(|l| l.0 < OLD_LISTS) && self.s.para.set.is_empty() && !self.s.para.in_table {
            self.old_last = None;
        }
        if let Some(story) = self.stories.last_mut() {
            story.end_para(&self.s.para, &self.s.letters, more, &self.t);
        }
    }

    fn toggle(&mut self, name: &'static str, p: Option<i32>) {
        if on(p) {
            self.s.letters.set.insert(name, format!("<w:{name}/>"));
        } else {
            self.s.letters.set.remove(name);
        }
    }

    fn letter(&mut self, name: &'static str, xml: String) {
        self.s.letters.set.insert(name, xml);
    }

    fn para(&mut self, name: &'static str, p: Option<i32>) {
        if on(p) {
            self.s.para.set.insert(name, format!("<w:{name}/>"));
        } else {
            self.s.para.set.remove(name);
        }
    }

    fn under(&mut self, kind: &'static str, p: Option<i32>) {
        if on(p) {
            let color = self.s.letters.set.get("u").and_then(|u| u.split("w:color=").nth(1)).map(|c| format!(" w:color={}", c.trim_end_matches("/>"))).unwrap_or_default();
            self.letter("u", format!(r#"<w:u w:val="{kind}"{color}/>"#));
        } else {
            self.s.letters.set.remove("u");
        }
    }

    fn line(&mut self, change: impl Fn(&mut Line)) {
        match self.round {
            Round::Para(side) => change(self.s.para.lines.entry(side).or_default()),
            Round::Box => ["top", "left", "bottom", "right"].into_iter().for_each(|s| change(self.s.para.lines.entry(s).or_default())),
            Round::Letters => {
                let mut l = Line::default();
                if let Some(x) = self.s.letters.set.get("bdr") {
                    l = shapes::line_of(x);
                }
                change(&mut l);
                let color = if l.color > 0 { hex(&self.t, l.color) } else { "auto".into() };
                self.letter("bdr", format!(r#"<w:bdr w:val="{}" w:sz="{}" w:space="{}" w:color="{color}"/>"#, if l.kind.is_empty() { "single" } else { l.kind }, (l.width as f32 * 0.4).round(), l.space / 20));
            }
            Round::Cell(side) => change(self.row.next.lines.entry(side).or_default()),
            Round::Row(side) => change(self.row.lines.entry(side).or_default()),
            Round::Page(side) => change(self.section.page_lines.entry(side).or_default()),
            Round::None => {}
        }
    }

    fn setting(&mut self, name: &'static str, xml: String) {
        self.settings.insert(name, xml);
    }

    /// The end of a section, for a paragraph's settings or the document's.
    fn section_xml(&self) -> String {
        let s = &self.section;
        let of = |name: &str, usual: i32| s.set.get(name).or_else(|| self.page.get(name)).copied().unwrap_or(usual);
        let mut x = String::from("<w:sectPr>");
        for ((kind, which), part) in &s.parts {
            x.push_str(&format!(r#"<w:{kind}Reference w:type="{which}" r:id="{part}"/>"#));
        }
        for (tag, set) in [("footnotePr", &s.note_set), ("endnotePr", &s.end_set)] {
            if !set.is_empty() {
                x.push_str(&format!("<w:{tag}>{}</w:{tag}>", ["pos", "numFmt", "numStart", "numRestart"].iter().filter_map(|k| set.get(k).map(String::as_str)).collect::<String>()));
            }
        }
        let (w, h) = (of("w", 12_240), of("h", 15_840));
        let wide = of("wide", 0) != 0;
        x.push_str(&el("type", if s.start.is_empty() { "nextPage" } else { s.start }));
        x.push_str(&format!(r#"<w:pgSz w:w="{w}" w:h="{h}"{}/>"#, if wide { r#" w:orient="landscape""# } else { "" }));
        x.push_str(&format!(
            r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="{}"/>"#,
            of("top", 1440),
            of("right", 1800),
            of("bottom", 1440),
            of("left", 1800),
            of("header", 720),
            of("footer", 720),
            of("gutter", 0)
        ));
        if !s.page_lines.is_empty() {
            let from = if s.lines_from_page { "page" } else { "text" };
            let on = ["allPages", "firstPage", "notFirstPage"].get(s.lines_on as usize).unwrap_or(&"allPages");
            let lines: String = ["top", "left", "bottom", "right"].iter().filter_map(|n| Some(s.page_lines.get(n)?.xml(n, &self.t.colors))).collect();
            x.push_str(&format!(r#"<w:pgBorders w:display="{on}" w:offsetFrom="{from}">{lines}</w:pgBorders>"#));
        }
        if let Some(by) = s.set.get("lineBy").filter(|n| **n > 0) {
            let restart = ["newPage", "newSection", "continuous"].get(of("lineRestart", 0) as usize).unwrap_or(&"newPage");
            x.push_str(&format!(r#"<w:lnNumType w:countBy="{by}" w:start="{}" w:distance="{}" w:restart="{restart}"/>"#, of("lineStart", 1) - 1, of("lineApart", 0)));
        }
        let start = if of("restart", 0) != 0 { format!(r#" w:start="{}""#, of("pageStart", 1)) } else { String::new() };
        x.push_str(&format!(r#"<w:pgNumType{start} w:fmt="{}"/>"#, number_format(of("pageFormat", 0))));
        let n = of("cols", 1).clamp(1, 45);
        if n > 1 {
            let own = s.cols.iter().any(|c| c.0 > 0);
            let sep = if of("colLine", 0) != 0 { r#" w:sep="1""# } else { "" };
            x.push_str(&format!(r#"<w:cols w:num="{n}" w:space="{}" w:equalWidth="{}"{sep}>"#, of("colGap", 720), u8::from(!own)));
            if own {
                for (w, gap) in s.cols.iter().take(n as usize) {
                    x.push_str(&format!(r#"<w:col w:w="{w}" w:space="{gap}"/>"#));
                }
            }
            x.push_str("</w:cols>");
        }
        if let Some(v) = s.set.get("vAlign") {
            x.push_str(&el("vAlign", ["top", "center", "both", "bottom"].get(*v as usize).unwrap_or(&"top")));
        }
        if s.title {
            x.push_str("<w:titlePg/>");
        }
        if of("flow", 0) == 1 {
            x.push_str(&el("textDirection", "tbRl"));
        }
        if of("rtl", 0) != 0 {
            x.push_str("<w:bidi/>");
        }
        if of("rtlGutter", 0) != 0 {
            x.push_str("<w:rtlGutter/>");
        }
        if !s.grid.is_empty() || s.set.contains_key("gridLine") {
            let kind = if s.grid.is_empty() { "default" } else { s.grid };
            x.push_str(&format!(r#"<w:docGrid w:type="{kind}" w:linePitch="{}" w:charSpace="{}"/>"#, of("gridLine", 360), of("gridChar", 0)));
        }
        x + "</w:sectPr>"
    }
}

/// The text of a list's level: how many letters, then those letters, the numbers of levels among them.
fn level_text(given: &[u32]) -> String {
    let n = given.first().copied().unwrap_or(0) as usize;
    let mut out = String::new();
    for c in given.iter().skip(1).take(n) {
        match c {
            0..=8 => out.push_str(&format!("%{}", c + 1)),
            c => out.extend(char::from_u32(*c)),
        }
    }
    out
}

/// Where the numbers of lists kept from Word 6 start.
const OLD_LISTS: i32 = 1_000_000;

/// The name of number format `n` (`\levelnfcN`, `\pgn…`).
fn number_format(n: i32) -> &'static str {
    const NAMES: [&str; 58] = [
        "decimal", "upperRoman", "lowerRoman", "upperLetter", "lowerLetter", "ordinal", "cardinalText", "ordinalText", "hex", "chicago", "ideographDigital", "japaneseCounting", "aiueo", "iroha", "decimalFullWidth",
        "decimalHalfWidth", "japaneseLegal", "japaneseDigitalTenThousand", "decimalEnclosedCircle", "decimalFullWidth2", "aiueoFullWidth", "irohaFullWidth", "decimalZero", "bullet", "ganada", "chosung", "decimalEnclosedFullstop",
        "decimalEnclosedParen", "decimalEnclosedCircleChinese", "ideographEnclosedCircle", "ideographTraditional", "ideographZodiac", "ideographZodiacTraditional", "taiwaneseCounting", "ideographLegalTraditional",
        "taiwaneseCountingThousand", "taiwaneseDigital", "chineseCounting", "chineseLegalSimplified", "chineseCountingThousand", "decimal", "koreanDigital", "koreanCounting", "koreanLegal", "koreanDigital2", "hebrew1", "arabicAlpha",
        "hebrew2", "arabicAbjad", "hindiVowels", "hindiConsonants", "hindiNumbers", "hindiCounting", "thaiLetters", "thaiNumbers", "thaiCounting", "vietnameseCounting", "numberInDash",
    ];
    match n {
        58 => "russianLower",
        59 => "russianUpper",
        255 => "none",
        n => usize::try_from(n).ok().and_then(|n| NAMES.get(n)).copied().unwrap_or("decimal"),
    }
}

impl Form {
    fn xml(&self) -> String {
        let named = |tag: &str, v: &str| if v.is_empty() { String::new() } else { format!(r#"<w:{tag} w:type="text" w:val="{}"/>"#, escaped(v)) };
        let mut x = String::from("<w:ffData>");
        if !self.name.is_empty() {
            x.push_str(&el("name", &self.name));
        }
        x.push_str(&el("enabled", u8::from(!self.locked)));
        x.push_str(&el("calcOnExit", u8::from(self.calc)));
        x.push_str(&named("helpText", &self.help));
        x.push_str(&named("statusText", &self.status));
        match self.kind {
            0 => {
                x.push_str("<w:textInput>");
                if !self.default.is_empty() {
                    x.push_str(&el("default", &self.default));
                }
                if self.longest > 0 {
                    x.push_str(&el("maxLength", self.longest));
                }
                x.push_str("</w:textInput>");
            }
            1 => {
                x.push_str("<w:checkBox>");
                x.push_str(&self.size.map_or("<w:sizeAuto/>".to_string(), |s| el("size", s)));
                x.push_str(&el("default", self.given.unwrap_or(0)));
                // 25: as it was meant.
                if let Some(r) = self.result.filter(|r| *r < 2) {
                    x.push_str(&el("checked", r));
                }
                x.push_str("</w:checkBox>");
            }
            _ => {
                x.push_str("<w:ddList>");
                if let Some(r) = self.result.filter(|r| *r < 25) {
                    x.push_str(&el("result", r));
                }
                x.push_str(&el("default", self.given.unwrap_or(0)));
                self.items.iter().for_each(|i| x.push_str(&el("listEntry", i)));
                x.push_str("</w:ddList>");
            }
        }
        x + "</w:ffData>"
    }
}
