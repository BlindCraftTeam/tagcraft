//! What a Word file's fields show when the file keeps no result for them. Word works these out
//! itself each time it shows them: buttons (`MACROBUTTON`, `GOTOBUTTON`), `SYMBOL`, the automatic
//! numbers (`AUTONUM`, `AUTONUMLGL`, `AUTONUMOUT`, `LISTNUM`), and `EQ`, which older files use for
//! equations and for phonetic guides over East Asian text.

use crate::wordeq;
use std::sync::Arc;
use wordcraft_doc::section::NumFormat;
use wordcraft_doc::styles::StyleSheet;
use wordcraft_doc::{Block, CharProps, Document, InlineObject, Paragraph};

/// Tables in tables this deep are left as they are.
const MAX_DEPTH: usize = 16;
/// The levels a number can have: nine of headings, and the text under them.
const LEVELS: usize = 10;

/// Gives every such field in the document what it shows.
pub fn show(doc: &mut Document) {
    let styles = doc.styles.clone();
    let mut numbers = Numbers::default();
    walk(&mut doc.body, &styles, &mut numbers, 0);
    for part in doc.parts.values_mut() {
        walk(&mut part.blocks, &styles, &mut Numbers::default(), 0);
    }
}

fn walk(blocks: &mut [Arc<Block>], styles: &StyleSheet, numbers: &mut Numbers, depth: usize) {
    for block in blocks {
        let wanted = match &**block {
            Block::Para(p) => p.objects.iter().any(is_wanted),
            Block::Table(_) => depth < MAX_DEPTH,
        };
        if !wanted {
            continue;
        }
        match Arc::make_mut(block) {
            Block::Para(p) => paragraph(p, styles, numbers),
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    walk(&mut cell.blocks, styles, numbers, depth + 1);
                }
            }
        }
    }
}

const NAMES: [&str; 8] = ["MACROBUTTON", "GOTOBUTTON", "SYMBOL", "AUTONUM", "AUTONUMLGL", "AUTONUMOUT", "LISTNUM", "EQ"];

/// The field's name, one of [`NAMES`], and what follows it in the field's code.
fn code(instr: &str) -> Option<(&'static str, &str)> {
    let instr = instr.trim();
    let end = instr.find(|c: char| c.is_whitespace() || c == '\\').unwrap_or(instr.len());
    let (name, rest) = instr.split_at(end);
    NAMES.into_iter().find(|n| n.eq_ignore_ascii_case(name)).map(|n| (n, rest.trim()))
}

fn is_wanted(o: &InlineObject) -> bool {
    matches!(o, InlineObject::Field { instr, result, .. } if result.trim().is_empty() && code(instr).is_some())
}

/// What a field is put in the text as.
enum Shown {
    Object(InlineObject),
    Symbol { c: char, font: Option<String>, size: Option<f32> },
}

fn paragraph(p: &mut Paragraph, styles: &StyleSheet, numbers: &mut Numbers) {
    let level = styles.resolve_para(&p.props).outline_level.map_or(LEVELS - 1, |l| usize::from(l).min(LEVELS - 2));
    // from the last to the first, so that a change doesn't move those still to come; the numbers are
    // counted from the first
    let mut changes = Vec::new();
    for (at, o) in p.objects_with_offsets() {
        if !is_wanted(o) {
            continue;
        }
        let InlineObject::Field { instr, locked, dirty, code: shows_code, form, .. } = o else { continue };
        let Some((name, rest)) = code(instr) else { continue };
        let with = |result: String| {
            Shown::Object(InlineObject::Field { instr: instr.clone(), result, locked: *locked, dirty: *dirty, code: *shows_code, form: form.clone() })
        };
        let shown = match name {
            "MACROBUTTON" | "GOTOBUTTON" => rest.split_once(char::is_whitespace).map(|(_, text)| with(text.trim().to_string())),
            "SYMBOL" => symbol(rest),
            "LISTNUM" => Some(with(numbers.list(rest))),
            "EQ" => {
                let size = styles.resolve_char(p.props.style.as_deref(), p.props_of_char(at)).size;
                wordeq::read(rest, size).map(Shown::Object)
            }
            _ => Some(with(numbers.automatic(name, rest, level))),
        };
        changes.extend(shown.map(|s| (at, s)));
    }
    for (at, shown) in changes.into_iter().rev() {
        match shown {
            Shown::Object(new) => {
                if let Some(o) = p.object_at_mut(at) {
                    *o = new;
                }
            }
            Shown::Symbol { c, font, size } => {
                let props = p.props_of_char(at).clone();
                let props = CharProps { sym_font: font, size: size.or(props.size), ..props };
                if p.delete(at, at + '\u{FFFC}'.len_utf8()).is_ok() {
                    let _ = p.insert_text(at, c.encode_utf8(&mut [0; 4]), &props);
                }
            }
        }
    }
    p.touch();
}

/// The words of a field's code; a word in quotation marks can hold spaces.
fn words(code: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted) = (Vec::new(), String::new(), false);
    for c in code.chars() {
        match c {
            '"' | '\u{201C}' | '\u{201D}' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// `SYMBOL 183 \f "Symbol" \s 10`: the character of a font, by its number.
fn symbol(rest: &str) -> Option<Shown> {
    let words = words(rest);
    let first = words.first()?;
    let number = match first.strip_prefix("0x").or_else(|| first.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => first.parse::<u32>().ok(),
    };
    let number = number.or_else(|| Some(u32::from(first.chars().next()?)))?;
    let after = |switch: &str| words.iter().position(|w| w.eq_ignore_ascii_case(switch)).and_then(|i| words.get(i + 1));
    let font = after("\\f").cloned();
    let size = after("\\s").and_then(|s| s.parse::<f32>().ok()).filter(|s| (1.0..=1638.0).contains(s));
    let unicode = words.iter().any(|w| w.eq_ignore_ascii_case("\\u"));
    let c = match number {
        // a symbol font's own characters
        0x20..=0xFF if font.as_deref().is_some_and(wordcraft_doc::symbol_fonts::is_symbol_font) => char::from_u32(0xF000 + number),
        0x80..=0x9F if !unicode => western(number as u8),
        _ => char::from_u32(number),
    };
    c.filter(|c| !c.is_control()).map(|c| Shown::Symbol { c, font, size })
}

/// A character of Windows' Western code page past ASCII, where it is not Latin-1's.
fn western(b: u8) -> Option<char> {
    const FROM_80: [char; 32] = [
        '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
    ];
    FROM_80.get(usize::from(b).checked_sub(0x80)?).copied().filter(|c| *c != '\0')
}

/// The numbers counted so far, by level.
#[derive(Default)]
struct Numbers {
    /// For each of the three automatic numbers.
    automatic: [[u32; LEVELS]; 3],
    /// For each list `LISTNUM` names.
    lists: std::collections::BTreeMap<String, ([u32; 9], usize)>,
}

use NumFormat::{Decimal, LowerLetter, LowerRoman, UpperLetter, UpperRoman};

/// What comes before a level's number, the kind of number, and what comes after it.
type Look = (&'static str, NumFormat, &'static str);

const OUTLINE: [Look; 9] = [
    ("", UpperRoman, "."),
    ("", UpperLetter, "."),
    ("", Decimal, "."),
    ("", LowerLetter, ")"),
    ("(", Decimal, ")"),
    ("(", LowerLetter, ")"),
    ("(", LowerRoman, ")"),
    ("(", LowerLetter, ")"),
    ("(", LowerRoman, ")"),
];
const NUMBERS: [Look; 9] = [
    ("", Decimal, ")"),
    ("", LowerLetter, ")"),
    ("", LowerRoman, ")"),
    ("(", Decimal, ")"),
    ("(", LowerLetter, ")"),
    ("(", LowerRoman, ")"),
    ("", Decimal, "."),
    ("", LowerLetter, "."),
    ("", LowerRoman, "."),
];

fn count<const N: usize>(counts: &mut [u32; N], level: usize) {
    if let Some(n) = counts.get_mut(level) {
        *n = n.saturating_add(1);
    }
    counts.iter_mut().skip(level + 1).for_each(|n| *n = 0);
}

fn legal(counts: &[u32], level: usize) -> String {
    let used: Vec<String> = counts.iter().take(level + 1).filter(|n| **n > 0).map(u32::to_string).collect();
    used.join(".")
}

fn looks((before, format, after): Look, n: u32) -> String {
    format!("{before}{}{after}", format.format(n))
}

impl Numbers {
    /// `AUTONUM` (1., 2., …), `AUTONUMLGL` (1.1.1.) and `AUTONUMOUT` (I., A., 1., …): each
    /// paragraph's number among those of its level, the heading's or that of the text under it.
    fn automatic(&mut self, name: &str, rest: &str, level: usize) -> String {
        let kind = match name {
            "AUTONUMLGL" => 1,
            "AUTONUMOUT" => 2,
            _ => 0,
        };
        let counts = &mut self.automatic[kind];
        count(counts, level);
        let words = words(rest);
        // `\s` gives the mark after the number, `\e` leaves it out
        let mark = match words.iter().position(|w| w.eq_ignore_ascii_case("\\s")).and_then(|i| words.get(i + 1)) {
            Some(mark) => mark.chars().take(1).collect(),
            None if words.iter().any(|w| w.eq_ignore_ascii_case("\\e")) => String::new(),
            None => ".".to_string(),
        };
        match kind {
            1 => format!("{}{mark}", legal(counts, level)),
            2 => {
                // the text under a heading is one level below it
                let shown = if level + 1 == LEVELS { counts.iter().take(level).filter(|n| **n > 0).count() } else { level };
                looks(OUTLINE[shown.min(8)], counts[level])
            }
            _ => format!("{}{mark}", counts[level]),
        }
    }

    /// `LISTNUM list \l level \s start`.
    fn list(&mut self, rest: &str) -> String {
        let words = words(rest);
        let after = |switch: &str| words.iter().position(|w| w.eq_ignore_ascii_case(switch)).and_then(|i| words.get(i + 1)?.parse::<u32>().ok());
        let name = words.first().filter(|w| !w.starts_with('\\')).map_or("NumberDefault", String::as_str);
        let (counts, last) = self.lists.entry(name.to_lowercase()).or_default();
        let level = after("\\l").map_or(*last, |l| (l as usize).clamp(1, 9) - 1);
        *last = level;
        count(counts, level);
        if let Some(start) = after("\\s") {
            counts[level] = start;
        }
        match name.to_lowercase().as_str() {
            "legaldefault" => format!("{}.", legal(counts, level)),
            "outlinedefault" => looks(OUTLINE[level], counts[level]),
            _ => looks(NUMBERS[level], counts[level]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(instr: &str) -> InlineObject {
        InlineObject::Field { instr: instr.into(), result: String::new(), locked: false, dirty: false, code: false, form: String::new() }
    }

    /// A document of one paragraph a field, in the styles named before `:`.
    fn shown(fields: &[(&str, &str)]) -> Document {
        let mut d = Document::from_text(&vec!["x"; fields.len()].join("\n"));
        for (block, (style, instr)) in d.body.iter_mut().zip(fields) {
            let Block::Para(p) = Arc::make_mut(block) else { panic!("no paragraph") };
            p.props.style = (!style.is_empty()).then(|| style.to_string());
            p.insert_object(0, field(instr), &CharProps::default()).unwrap();
        }
        show(&mut d);
        d
    }

    fn results(fields: &[(&str, &str)]) -> Vec<String> {
        let para = |b: &Arc<Block>| match &**b {
            Block::Para(p) => p.objects.iter().map(|o| if let InlineObject::Field { result, .. } = o { result.clone() } else { "?".into() }).collect(),
            Block::Table(_) => String::new(),
        };
        shown(fields).body.iter().map(para).collect()
    }

    #[test]
    fn a_button_shows_its_text() {
        assert_eq!(results(&[("", "MACROBUTTON NoMacro [Click here and type]"), ("", "GOTOBUTTON _Toc1 7"), ("", "PRIVATE x")]), ["[Click here and type]", "7", ""]);
    }

    #[test]
    fn automatic_numbers_count_by_heading_level() {
        let h = |n: usize| ["Heading1", "Heading2"][n];
        assert_eq!(results(&[("", "AUTONUM"), ("", "AUTONUM"), (h(0), "AUTONUM"), ("", "AUTONUM"), ("", "AUTONUM \\s )")]), ["1.", "2.", "1.", "1.", "2)"]);
        assert_eq!(results(&[(h(0), "AUTONUMLGL"), (h(1), "AUTONUMLGL"), (h(1), "AUTONUMLGL"), ("", "AUTONUMLGL \\e")]), ["1.", "1.1.", "1.2.", "1.2.1"]);
        assert_eq!(results(&[(h(0), "AUTONUMOUT"), (h(1), "AUTONUMOUT"), ("", "AUTONUMOUT"), (h(0), "AUTONUMOUT")]), ["I.", "A.", "1.", "II."]);
        assert_eq!(results(&[("", "LISTNUM"), ("", "LISTNUM \\l 2"), ("", "LISTNUM"), ("", "LISTNUM \\l 1 \\s 5"), ("", "LISTNUM LegalDefault")]), ["1)", "a)", "b)", "5)", "1."]);
    }

    #[test]
    fn a_symbol_is_its_fonts_character() {
        let d = shown(&[("", "SYMBOL 183 \\f \"Symbol\" \\s 10 \\h"), ("", "SYMBOL 0x99"), ("", "SYMBOL 8364 \\u")]);
        let got: Vec<_> = d
            .body
            .iter()
            .map(|b| match &**b {
                Block::Para(p) => (p.text.clone(), p.runs[0].props.sym_font.clone(), p.runs[0].props.size),
                Block::Table(_) => panic!("no table here"),
            })
            .collect();
        assert_eq!(got, [("\u{F0B7}x".into(), Some("Symbol".into()), Some(10.0)), ("™x".into(), None, None), ("€x".into(), None, None)]);
    }
}
