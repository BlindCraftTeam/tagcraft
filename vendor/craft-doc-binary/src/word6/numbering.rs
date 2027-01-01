//! TagCraft: the bullets and numbering of Word 6.0/95 files. These versions had no lists: a
//! paragraph (or its style) carries the whole description of its number, the `ANLD` (sprm 12), and
//! its level (sprm 13): 0 none, 1 to 9 a level of the section's outline numbering (the `OLST` of
//! the section's sprm 133), 10 a number, 11 a bullet, 12 passed over without ending the numbering.
//! Numbering 10 starts again after a paragraph that has none.
//!
//! Each different description becomes a template, whose number the paragraph's translated
//! formatting names as its list; [`Lists::resolve`] then turns the templates of a story's
//! paragraphs into the document's lists, once the paragraphs are known in their order.

use std::cell::RefCell;
use std::collections::HashMap;

use craft_wordmodel::props::{Align, CharProps, NumRef, TabStop, TextColor};
use craft_wordmodel::section::NumFormat;
use craft_wordmodel::styles::StyleSheet;
use craft_wordmodel::numbering::{AbstractNum, Level, LevelSuffix, Num, Numbering};

use super::Font;
use super::sprm::{self, put};
use crate::table::ParaOut;

/// The sprms that carry the description and the level.
pub(super) const SPRM_ANLD: u8 = 12;
const SPRM_LEVEL: u8 = 13;
/// `ANLV`: one level's description; `ANLD`: one with its text; `OLST`: nine with theirs.
const CB_ANLV: usize = 16;
const CB_ANLD: usize = 52;
const OFF_ANLD_TEXT: usize = 20;
const CB_OLST: usize = 212;
const OFF_OLST_TEXT: usize = 148;
/// The list numbers a paragraph's sprm can name are 1 to 0x07FE: the last stands for level 12.
const PASSED_OVER: u16 = 0x07FE;
/// Most lists made for one document: far more than any real file's.
const MAX_LISTS: usize = 100_000;
/// Two places this close (points) are one.
const SAME_PLACE: f32 = 0.5;

/// What a grpprl says of its paragraph's numbering.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ListFacts {
    level: Option<u8>,
    anld: Option<Vec<u8>>,
}

impl ListFacts {
    pub(super) fn of(grpprl: &[u8], far_east: bool) -> ListFacts {
        let mut facts = ListFacts::default();
        for (op, v) in sprm::iter(grpprl, far_east) {
            match op {
                SPRM_ANLD if v.len() >= CB_ANLD => facts.anld = v.get(..CB_ANLD).map(<[u8]>::to_vec),
                SPRM_LEVEL => facts.level = v.first().copied(),
                _ => {}
            }
        }
        facts
    }

    /// These facts, and `under`'s where they say nothing.
    pub(super) fn or(self, under: &ListFacts) -> ListFacts {
        ListFacts { level: self.level.or(under.level), anld: self.anld.or_else(|| under.anld.clone()) }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.level.is_none() && self.anld.is_none()
    }
}

/// One level of a numbering, read from its `ANLV` and its text.
#[derive(Clone, Debug, PartialEq)]
struct Described {
    format: NumFormat,
    /// The text before and after the number; a bullet's own character is in the first.
    before: String,
    after: String,
    /// The number follows that of the level above.
    with_previous: bool,
    /// The lines after the first hang from the text (`fHang`).
    hang: bool,
    align: Align,
    /// From the number to the text, and the least space between them, points.
    indent: f32,
    space: f32,
    start: u32,
    chr: CharProps,
}

impl Described {
    fn read(anlv: &[u8], text: &[u8], fonts: &[Font], code_page: u16) -> Option<Described> {
        let u16_at = |at: usize| anlv.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let (&nfc, &n_before, &n_after) = (anlv.first()?, anlv.get(1)?, anlv.get(2)?);
        let (&set, &is, &line) = (anlv.get(3)?, anlv.get(4)?, anlv.get(5)?);
        let (ftc, hps, start) = (u16_at(6)?, u16_at(8)?, u16_at(10)?);
        let (indent, space) = (u16_at(12)? as i16, u16_at(14)? as i16);
        // 0x8001 and 0xFFFF name no font, and are past any font table's end.
        let font = fonts.get(usize::from(ftc)).filter(|_| ftc < 0x8000);
        let symbol = font.is_some_and(Font::is_symbol);
        let read = |bytes: &[u8]| -> String {
            match symbol {
                true => bytes.iter().filter_map(|&b| char::from_u32(0xF000 + u32::from(b))).collect(),
                false => crate::piece::bytes_text(font.and_then(Font::code_page).unwrap_or(code_page), bytes),
            }
        };
        let (n_before, n_after) = (usize::from(n_before), usize::from(n_after));
        let before = read(text.get(..n_before.min(text.len())).unwrap_or_default());
        let after = read(text.get(n_before..(n_before + n_after).min(text.len())).unwrap_or_default());
        let format = match (nfc, symbol) {
            (0xFF, _) | (_, true) if before.is_empty() && after.is_empty() => NumFormat::None,
            (0xFF, _) | (_, true) => NumFormat::Bullet,
            _ => crate::list::num_format(nfc),
        };
        let flag = |set_bit: u8, on: bool| (set & set_bit != 0).then_some(on);
        let chr = CharProps {
            font: font.map(|f| f.name.clone()).filter(|n| !n.is_empty()),
            size: (2..=3276).contains(&hps).then(|| f32::from(hps) / 2.0),
            bold: flag(0x10, is & 0x08 != 0),
            italic: flag(0x20, is & 0x10 != 0),
            small_caps: flag(0x40, is & 0x20 != 0),
            caps: flag(0x80, is & 0x40 != 0),
            strike: (is & 0x01 != 0).then_some(is & 0x80 != 0),
            color: crate::fmt::ico(line >> 3).map(TextColor::Rgb),
            ..CharProps::default()
        };
        Some(Described {
            format,
            before,
            after,
            with_previous: set & 0x04 != 0,
            hang: set & 0x08 != 0,
            align: match set & 3 {
                1 => Align::Center,
                2 => Align::Right,
                _ => Align::Left,
            },
            indent: f32::from(indent.unsigned_abs().min(31_680)) / 20.0,
            space: f32::from(space.unsigned_abs().min(31_680)) / 20.0,
            start: u32::from(start),
            chr,
        })
    }

    /// The model's level `n` (0 to 8) of this description; `above` is the text of the one over it.
    fn level(&self, n: u8, above: &str) -> Level {
        let text = match self.format {
            NumFormat::Bullet => format!("{}{}", self.before, self.after),
            NumFormat::None => String::new(),
            _ => format!("{}{}%{}{}", if self.with_previous { above } else { "" }, self.before, n + 1, self.after),
        };
        Level {
            start: self.start,
            format: self.format,
            text,
            align: self.align,
            // The paragraphs hold their own indents ([`Lists::place`]).
            indent: 0.0,
            hanging: 0.0,
            suffix: match (self.indent > 0.0, self.space > 0.0) {
                (true, _) => LevelSuffix::Tab,
                (false, true) => LevelSuffix::Space,
                (false, false) => LevelSuffix::Nothing,
            },
            chr: self.chr.clone(),
            tab: Some(word_shapes::numbers::old_room(self.indent, self.space)),
            ..Level::default()
        }
    }
}

/// What a paragraph's translated formatting names as its list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Template {
    /// A number or a bullet of its own description.
    Single(Vec<u8>),
    /// A level of the section's outline, or of what such paragraphs say of it themselves.
    Outline,
}

/// The document's lists: the templates met in its formatting, and the lists made of them.
#[derive(Default)]
pub(crate) struct Lists {
    fonts: Vec<Font>,
    code_page: u16,
    /// Where each section ends (characters of the main text) and its `OLST`.
    outlines: Vec<(u32, Option<Vec<u8>>)>,
    templates: RefCell<Templates>,
    made: RefCell<Made>,
}

#[derive(Default)]
struct Templates {
    all: Vec<Template>,
    ids: HashMap<Template, u16>,
    /// What the outline's paragraphs say of their own levels: the first description of each.
    levels: [Option<Vec<u8>>; 9],
}

#[derive(Default)]
struct Made {
    numbering: Numbering,
    /// The abstract list of each single template, and a bullet's one list.
    singles: HashMap<u16, (u32, Described)>,
    bullets: HashMap<u16, u32>,
    /// The list of each different outline, with its levels.
    outlines: HashMap<Option<Vec<u8>>, (u32, Vec<Option<Described>>)>,
}

impl Made {
    fn add_abstract(&mut self, levels: Vec<Level>) -> u32 {
        let id = self.numbering.abstracts.len() as u32;
        self.numbering.abstracts.push(AbstractNum { id, levels, ..AbstractNum::default() });
        id
    }

    fn add_num(&mut self, abstract_id: u32, start_overrides: Vec<(u8, u32)>) -> Option<u32> {
        let id = u32::try_from(self.numbering.nums.len()).ok().filter(|&n| (n as usize) < MAX_LISTS)? + 1;
        self.numbering.nums.push(Num { id, abstract_id, start_overrides, ..Num::default() });
        Some(id)
    }
}

impl Lists {
    pub(super) fn new(fonts: Vec<Font>, code_page: u16, outlines: Vec<(u32, Option<Vec<u8>>)>) -> Lists {
        Lists { fonts, code_page, outlines, ..Lists::default() }
    }

    /// Appends to a paragraph's translated formatting the list and the level `facts` put it in.
    pub(super) fn name(&self, facts: &ListFacts, out: &mut Vec<u8>) {
        let mut set = |list: u16, level: u8| {
            put(out, 0x260A, &[level]);
            put(out, 0x460B, &list.to_le_bytes());
        };
        let mut templates = self.templates.borrow_mut();
        match (facts.level, &facts.anld) {
            (Some(level @ 1..=9), anld) => {
                let slot = templates.levels.get_mut(usize::from(level - 1));
                if let (Some(slot @ None), Some(anld)) = (slot, anld) {
                    *slot = Some(anld.clone());
                }
                if let Some(id) = templates.id(Template::Outline) {
                    set(id, level - 1);
                }
            }
            (Some(10 | 11), Some(anld)) => {
                if let Some(id) = templates.id(Template::Single(anld.clone())) {
                    set(id, 0);
                }
            }
            (Some(12), _) => set(PASSED_OVER, 0),
            (Some(_), _) => set(0, 0),
            (None, _) => {}
        }
    }

    /// Turns the templates the paragraphs of one story name into the document's lists, and gives
    /// each numbered paragraph the indents its number and text are placed with.
    pub(crate) fn resolve(&self, paras: &mut [ParaOut], sheet: &StyleSheet) {
        let templates = self.templates.borrow();
        let mut made = self.made.borrow_mut();
        // The lists of the numbered paragraphs since the last one with no number, by template.
        let mut block: HashMap<u16, u32> = HashMap::new();
        // Whether a paragraph of the table being read was numbered.
        let mut in_table = false;
        for p in paras {
            let row = p.row.as_deref();
            // The mark that ends a row holds no text; and the cells beside numbered ones have none
            // without ending the numbering down the column.
            if row.is_some_and(|r| r.ttp) {
                continue;
            }
            if row.is_none() {
                in_table = false;
            }
            let Some(NumRef { num, level }) = p.para.props.numbering.take() else {
                if !in_table {
                    block.clear();
                }
                continue;
            };
            let id = num as u16;
            if id == PASSED_OVER {
                continue;
            }
            in_table |= row.is_some();
            let found = match id.checked_sub(1).and_then(|i| templates.all.get(usize::from(i))) {
                Some(Template::Single(anld)) => self.single(&mut made, id, anld, &mut block).map(|(num, d)| (NumRef { num, level: 0 }, d)),
                Some(Template::Outline) => {
                    block.clear();
                    self.outline(&mut made, &templates, p.end_cp, level).map(|(num, d)| (NumRef { num, level }, d))
                }
                None => None,
            };
            if let Some((number, described)) = found {
                p.para.props.numbering = Some(number);
                Self::place(&mut p.para.props, &described, sheet);
            }
        }
    }

    /// The list of single template `id` in the block of numbered paragraphs being read.
    fn single(&self, made: &mut Made, id: u16, anld: &[u8], block: &mut HashMap<u16, u32>) -> Option<(u32, Described)> {
        if !made.singles.contains_key(&id) {
            let d = Described::read(anld.get(..CB_ANLV)?, anld.get(OFF_ANLD_TEXT..)?, &self.fonts, self.code_page)?;
            let list = made.add_abstract(vec![d.level(0, "")]);
            made.singles.insert(id, (list, d));
        }
        let (list, d) = made.singles.get(&id).cloned()?;
        let num = match d.format {
            NumFormat::None => return None,
            NumFormat::Bullet => match made.bullets.get(&id) {
                Some(&num) => num,
                None => {
                    let num = made.add_num(list, Vec::new())?;
                    made.bullets.insert(id, num);
                    num
                }
            },
            _ => match block.get(&id) {
                Some(&num) => num,
                None => {
                    let num = made.add_num(list, vec![(0, d.start)])?;
                    block.insert(id, num);
                    num
                }
            },
        };
        Some((num, d))
    }

    /// The list of the outline of the section that holds the paragraph ending at `end_cp`, and the
    /// description of `level` in it.
    fn outline(&self, made: &mut Made, templates: &Templates, end_cp: u32, level: u8) -> Option<(u32, Described)> {
        let section = self.outlines.partition_point(|(end, _)| *end < end_cp);
        let olst = self.outlines.get(section).or(self.outlines.last()).and_then(|(_, olst)| olst.clone());
        if !made.outlines.contains_key(&olst) {
            let read: Vec<Option<Described>> = match &olst {
                Some(olst) => {
                    let mut at = OFF_OLST_TEXT;
                    (0..9)
                        .map(|n| {
                            let anlv = olst.get(n * CB_ANLV..(n + 1) * CB_ANLV)?;
                            let text = olst.get(at..).unwrap_or_default();
                            at += usize::from(anlv[1]) + usize::from(anlv[2]);
                            Described::read(anlv, text, &self.fonts, self.code_page)
                        })
                        .collect()
                }
                None => templates
                    .levels
                    .iter()
                    .map(|anld| {
                        let anld = anld.as_ref()?;
                        Described::read(anld.get(..CB_ANLV)?, anld.get(OFF_ANLD_TEXT..)?, &self.fonts, self.code_page)
                    })
                    .collect(),
            };
            let mut above = String::new();
            let levels = read
                .iter()
                .enumerate()
                .map(|(n, d)| {
                    let level = match d {
                        Some(d) => d.level(n as u8, &above),
                        None => Level { format: NumFormat::None, text: String::new(), indent: 0.0, hanging: 0.0, ..Level::default() },
                    };
                    above.clone_from(&level.text);
                    level
                })
                .collect();
            let list = made.add_abstract(levels);
            let num = made.add_num(list, Vec::new())?;
            made.outlines.insert(olst.clone(), (num, read));
        }
        let (num, levels) = made.outlines.get(&olst)?;
        let d = levels.get(usize::from(level)).cloned().flatten().filter(|d| d.format != NumFormat::None)?;
        Some((*num, d))
    }

    /// Where a paragraph's number and text go: the number at the first line's start, the text
    /// after it by the description's indent, both measured from the paragraph's own indents (its
    /// style's where it has none).
    fn place(props: &mut craft_wordmodel::props::ParaProps, d: &Described, sheet: &StyleSheet) {
        let style = props.style.as_deref().and_then(|id| sheet.get(id)).map(|s| &s.para);
        let mut left = props.indent_left.or_else(|| style.and_then(|s| s.indent_left));
        let mut first = props.indent_first.or_else(|| style.and_then(|s| s.indent_first));
        if left.is_none() && first.is_none() && d.hang {
            (left, first) = (Some(d.indent), Some(-d.indent));
        }
        let (left, first) = (left.unwrap_or(0.0), first.unwrap_or(0.0));
        (props.indent_left, props.indent_first) = (Some(left), Some(first));
        let text = left + first + d.indent;
        // Text that does not start where the lines after it do needs a tab stop there.
        if d.indent > 0.0 && (text - left).abs() > SAME_PLACE {
            let tabs = props.tabs.get_or_insert_default();
            if !tabs.iter().any(|t| (t.pos - text).abs() < SAME_PLACE) {
                let at = tabs.partition_point(|t| t.pos < text);
                tabs.insert(at, TabStop { pos: text, align: Default::default(), leader: Default::default() });
            }
        }
    }

    /// The lists made.
    pub(crate) fn numbering(&self) -> Numbering {
        std::mem::take(&mut self.made.borrow_mut().numbering)
    }
}

impl Templates {
    /// The number of template `t`, 1 upwards; `None` past the numbers a paragraph's sprm can name.
    fn id(&mut self, t: Template) -> Option<u16> {
        if let Some(&id) = self.ids.get(&t) {
            return Some(id);
        }
        let id = u16::try_from(self.all.len() + 1).ok().filter(|&id| id < PASSED_OVER)?;
        self.all.push(t.clone());
        self.ids.insert(t, id);
        Some(id)
    }
}

/// The `OLST` of a section's grpprl, if it has one.
pub(super) fn outline_of(sepx: &[u8]) -> Option<Vec<u8>> {
    sprm::iter(sepx, false).filter(|(op, v)| *op == 133 && v.len() >= CB_OLST).last().and_then(|(_, v)| v.get(..CB_OLST)).map(<[u8]>::to_vec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_wordmodel::para::Paragraph;

    /// An `ANLD` of number format `nfc`, its text before and after, in font 0xFFFF (none).
    fn anld(nfc: u8, before: &str, after: &str, set: u8, start: u16, indent: u16) -> Vec<u8> {
        let mut v = vec![nfc, before.len() as u8, after.len() as u8, set, 0, 0, 0xFF, 0xFF, 0, 0];
        for n in [start, indent, 0] {
            v.extend_from_slice(&n.to_le_bytes());
        }
        v.extend_from_slice(&[0; 4]);
        v.extend_from_slice(before.as_bytes());
        v.extend_from_slice(after.as_bytes());
        v.resize(CB_ANLD, 0);
        v
    }

    fn facts(level: u8, anld: &[u8]) -> ListFacts {
        ListFacts { level: Some(level), anld: Some(anld.to_vec()) }
    }

    /// The paragraphs `each` describes, through [`Lists::name`] and [`Lists::resolve`].
    fn resolved(lists: &Lists, each: &[Option<ListFacts>]) -> Vec<Paragraph> {
        let mut paras: Vec<ParaOut> = each
            .iter()
            .enumerate()
            .map(|(i, facts)| {
                let mut grpprl = Vec::new();
                if let Some(facts) = facts {
                    lists.name(facts, &mut grpprl);
                }
                let mut para = Paragraph::new();
                para.props.numbering = crate::fmt::list_of(&grpprl).flatten();
                ParaOut { para, end_cp: i as u32 + 1, row: None }
            })
            .collect();
        lists.resolve(&mut paras, &StyleSheet::empty());
        paras.into_iter().map(|p| p.para).collect()
    }

    #[test]
    fn numbers_go_on_through_a_block_and_start_again_after_text_without_one() {
        let lists = Lists::new(Vec::new(), 1252, Vec::new());
        let one = facts(10, &anld(0, "", ".", 0x08, 3, 360));
        let over = ListFacts { level: Some(12), anld: None };
        let paras = resolved(&lists, &[Some(one.clone()), Some(over), Some(one.clone()), None, Some(one)]);
        let nums: Vec<Option<u32>> = paras.iter().map(|p| p.props.numbering.map(|n| n.num)).collect();
        assert_eq!(nums, [Some(1), None, Some(1), None, Some(2)]);
        let made = lists.numbering();
        assert_eq!(made.abstracts.len(), 1);
        let level = &made.abstracts[0].levels[0];
        assert_eq!((level.text.as_str(), level.format, level.start), ("%1.", NumFormat::Decimal, 3));
        assert!(made.nums.iter().all(|n| n.abstract_id == 0 && n.start_overrides == [(0, 3)]));
        // the text hangs from the number's indent, where the paragraph has none of its own
        assert_eq!((paras[0].props.indent_left, paras[0].props.indent_first, &paras[0].props.tabs), (Some(18.0), Some(-18.0), &None));
    }

    #[test]
    fn an_outline_builds_each_number_on_the_one_above() {
        let mut olst = vec![0u8; CB_OLST];
        // "1", then "1.1" (a full stop before, with the number above), then "(a)"
        for (n, level) in [[0, 0, 0, 0], [0, 1, 0, 4], [4, 1, 1, 0]].iter().enumerate() {
            olst[n * CB_ANLV..n * CB_ANLV + 4].copy_from_slice(level);
            olst[n * CB_ANLV + 10] = 1;
        }
        olst[OFF_OLST_TEXT..OFF_OLST_TEXT + 3].copy_from_slice(b".()");
        let lists = Lists::new(Vec::new(), 1252, vec![(100, Some(olst))]);
        let level = |n| Some(ListFacts { level: Some(n), anld: None });
        let paras = resolved(&lists, &[level(1), level(2), None, level(3)]);
        let nums: Vec<Option<NumRef>> = paras.iter().map(|p| p.props.numbering).collect();
        assert_eq!(nums, [Some(NumRef { num: 1, level: 0 }), Some(NumRef { num: 1, level: 1 }), None, Some(NumRef { num: 1, level: 2 })]);
        let made = lists.numbering();
        let texts: Vec<&str> = made.abstracts[0].levels.iter().take(3).map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["%1", "%1.%2", "(%3)"]);
    }

    #[test]
    fn a_bullet_is_its_character_in_its_font_and_level_0_ends_a_list() {
        let symbol = Font { name: "Symbol".into(), charset: 2, ..Font::default() };
        let lists = Lists::new(vec![symbol], 1252, Vec::new());
        let mut bullet = anld(0xFF, "x", "", 0, 0, 0);
        bullet[6..8].copy_from_slice(&0u16.to_le_bytes());
        bullet[OFF_ANLD_TEXT] = 0xB7;
        let paras = resolved(&lists, &[Some(facts(11, &bullet)), Some(ListFacts { level: Some(0), anld: None })]);
        assert_eq!(paras[1].props.numbering, None);
        assert!(paras[0].props.numbering.is_some());
        let made = lists.numbering();
        let level = &made.abstracts[0].levels[0];
        assert_eq!((level.format, level.text.as_str(), level.chr.font.as_deref()), (NumFormat::Bullet, "\u{F0B7}", Some("Symbol")));
        assert_eq!(level.suffix, LevelSuffix::Nothing);
    }
}
