//! TagCraft: fields, as the walk through a story meets their marks ([MS-DOC] §2.8.25 Plcfld): begin
//! (0x13), the instruction, separator (0x14), the result, end (0x15). They nest, in instructions and
//! in results, and a result can hold paragraphs.
//!
//! The model gets what the .docx reader gives it for the same field: a table of contents and an
//! `ADDIN` field are ranges round their result, which stays ordinary paragraphs; a hyperlink's result
//! is text that carries the link; a field with a picture in its result, or with tracked changes of its
//! own, is a range too; any other is one object with its result's text.

use craft_wordmodel::eq::{EncloseShape, EncloseStyle, Enclosure};
use craft_wordmodel::link::hyperlink_target;
use craft_wordmodel::para::InlineObject;
use craft_wordmodel::props::CharProps;

use crate::fib::Fib;
use crate::{Cost, ParaBuild, Work};

/// The English name of a kind of field ([MS-DOC] §2.9.90 flt): the reader knows fields by it, but a
/// file from another language's Word can have its own (`SEITE`, `PAGINA`) in the instruction.
fn english_name(kind: u8) -> Option<&'static str> {
    Some(match kind {
        0x03 => "REF",
        0x05 => "FTNREF",
        0x06 => "SET",
        0x07 => "IF",
        0x08 => "INDEX",
        0x0A => "STYLEREF",
        0x0C => "SEQ",
        0x0D => "TOC",
        0x0E => "INFO",
        0x0F => "TITLE",
        0x10 => "SUBJECT",
        0x11 => "AUTHOR",
        0x12 => "KEYWORDS",
        0x13 => "COMMENTS",
        0x14 => "LASTSAVEDBY",
        0x15 => "CREATEDATE",
        0x16 => "SAVEDATE",
        0x17 => "PRINTDATE",
        0x18 => "REVNUM",
        0x19 => "EDITTIME",
        0x1A => "NUMPAGES",
        0x1B => "NUMWORDS",
        0x1C => "NUMCHARS",
        0x1D => "FILENAME",
        0x1E => "TEMPLATE",
        0x1F => "DATE",
        0x20 => "TIME",
        0x21 => "PAGE",
        0x23 => "QUOTE",
        0x24 => "INCLUDE",
        0x25 => "PAGEREF",
        0x26 => "ASK",
        0x27 => "FILLIN",
        0x28 => "DATA",
        0x29 => "NEXT",
        0x2A => "NEXTIF",
        0x2B => "SKIPIF",
        0x2C => "MERGEREC",
        0x2D => "DDE",
        0x2E => "DDEAUTO",
        0x2F => "GLOSSARY",
        0x30 => "PRINT",
        0x31 => "EQ",
        0x32 => "GOTOBUTTON",
        0x33 => "MACROBUTTON",
        0x34 => "AUTONUMOUT",
        0x35 => "AUTONUMLGL",
        0x36 => "AUTONUM",
        0x37 => "IMPORT",
        0x38 => "LINK",
        0x39 => "SYMBOL",
        0x3A => "EMBED",
        0x3B => "MERGEFIELD",
        0x3C => "USERNAME",
        0x3D => "USERINITIALS",
        0x3E => "USERADDRESS",
        0x3F => "BARCODE",
        0x40 => "DOCVARIABLE",
        0x41 => "SECTION",
        0x42 => "SECTIONPAGES",
        0x43 => "INCLUDEPICTURE",
        0x44 => "INCLUDETEXT",
        0x45 => "FILESIZE",
        0x46 => "FORMTEXT",
        0x47 => "FORMCHECKBOX",
        0x48 => "NOTEREF",
        0x49 => "TOA",
        0x4B => "MERGESEQ",
        0x4F => "AUTOTEXT",
        0x51 => "ADDIN",
        0x53 => "FORMDROPDOWN",
        0x54 => "ADVANCE",
        0x55 => "DOCPROPERTY",
        0x57 => "CONTROL",
        0x58 => "HYPERLINK",
        0x59 => "AUTOTEXTLIST",
        0x5A => "LISTNUM",
        _ => return None,
    })
}

/// Where the fields of every story begin (character positions in the whole document, sorted), and
/// their kinds. `stories`: the pair in the FIB and where the story starts.
pub(crate) fn kinds(table: &[u8], fib: &Fib, stories: &[(usize, u32)]) -> Vec<(u32, u8)> {
    let mut out = Vec::new();
    for &(pair, base) in stories {
        let Some(plc) = fib.pair(pair).and_then(|(fc, lcb)| table.get(fc as usize..(fc as usize).saturating_add(lcb as usize))) else { continue };
        // n + 1 positions, then n FLDs of two bytes: the mark's character and, for a begin, the kind
        let n = plc.len().saturating_sub(4) / 6;
        let (cps, flds) = plc.split_at(4 * (n + 1).min(plc.len() / 4));
        for (cp, fld) in cps.as_chunks::<4>().0.iter().zip(flds.as_chunks::<2>().0) {
            if fld[0] & 0x1F == 0x13 {
                out.push((base.saturating_add(u32::from_le_bytes(*cp)), fld[1]));
            }
        }
    }
    out.sort_unstable();
    out
}

/// Fields nested deeper than this are not read as fields: their content goes to the one round them.
const MAX_DEPTH: usize = 32;
/// Most pieces of a result kept before they are put in the text.
const MAX_ITEMS: usize = 100_000;

/// A piece of a field's result.
enum Item {
    Text(String),
    Obj(Box<InlineObject>),
}

/// A field whose end has not been met.
struct Field {
    instr: String,
    /// What kind the file says it is; 0 where it doesn't.
    kind: u8,
    /// The separator was met: what follows is the result.
    result: bool,
    /// Its result goes straight into the text, between the two marks of a range.
    range: bool,
    /// A paragraph ended inside it: it is in the text already, and the rest of its result follows it.
    spilled: bool,
    items: Vec<(Item, CharProps)>,
    /// The formatting of the character that begins it, revision marks and all.
    props: CharProps,
    /// A form field's data, as the `w:ffData` element of a .docx file ([`crate::formfield`]).
    form: String,
    /// The size of the instruction's text, where it changes: (byte offset, points).
    sizes: Vec<(usize, Option<f32>)>,
    /// The number of the control a `CONTROL` field shows ([`Fields::control_at`]).
    control: Option<u32>,
}

/// The fields open at one place in a story.
#[derive(Default)]
pub(crate) struct Fields {
    open: Vec<Field>,
    /// Begins past [`MAX_DEPTH`], whose ends are still to come.
    ignored: usize,
}

fn name_is(instr: &str, name: &str) -> bool {
    instr.split_whitespace().next().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// Fields always kept as ranges: a table of contents, and what citation programs write.
fn is_range(instr: &str) -> bool {
    name_is(instr, "TOC") || instr.trim_start().get(..5).is_some_and(|k| k.eq_ignore_ascii_case("ADDIN"))
}

/// Enclosed characters (`eq \o\ac(○,字)`), with their style from the sizes in the instruction: Word
/// makes the sign larger than the text, or the text smaller than the sign.
fn enclosure(f: &Field) -> Option<Enclosure> {
    let mut e = Enclosure::parse(&f.instr)?;
    let size_at = |at: usize| f.sizes.iter().rev().find(|(start, _)| *start <= at).and_then(|(_, s)| *s);
    let sign = f.instr.char_indices().find(|(_, c)| EncloseShape::from_symbol(&c.to_string()) == Some(e.shape)).map(|(i, _)| i)?;
    let text = e.text.chars().next().and_then(|c| f.instr.get(sign..)?.find(c).map(|i| i + sign)).unwrap_or(sign);
    let base = f.props.size;
    e.style = match (size_at(sign), size_at(text)) {
        (Some(s), Some(t)) if s > t + 0.01 && base.is_none_or(|b| t >= b - 0.01) => EncloseStyle::Enlarge,
        (Some(s), None) if base.is_none_or(|b| s > b + 0.01) => EncloseStyle::Enlarge,
        _ => EncloseStyle::Shrink,
    };
    Some(e)
}

impl Field {
    /// Once the instruction is read: its name in English, if it has it in another language. A name
    /// that is English already stays, whatever kind the file says.
    fn settle_name(&mut self) {
        let Some(english) = english_name(self.kind) else { return };
        let Some(own) = self.instr.split_whitespace().next() else { return };
        let word = own.chars().all(char::is_alphabetic) && !(0..=u8::MAX).filter_map(english_name).any(|n| n.eq_ignore_ascii_case(own));
        if word {
            let at = self.instr.len() - self.instr.trim_start().len();
            let end = at + own.len();
            self.instr.replace_range(at..end, english);
            for (from, _) in self.sizes.iter_mut().filter(|(from, _)| *from >= end) {
                *from = *from - end + at + english.len();
            }
        }
    }

    /// The field's form data. Where the file's own can't be read (a damaged file, or Word 6.0/95,
    /// whose layout of it isn't published), a form field stays one, with what its name tells: a text
    /// field holds its result, and a check box is not ticked.
    fn form(&mut self) -> String {
        let made = std::mem::take(&mut self.form);
        if !made.is_empty() {
            made
        } else if name_is(&self.instr, "FORMTEXT") {
            "<w:ffData><w:enabled/><w:textInput></w:textInput></w:ffData>".into()
        } else if name_is(&self.instr, "FORMCHECKBOX") {
            "<w:ffData><w:enabled/><w:checkBox><w:sizeAuto/><w:default w:val=\"0\"/></w:checkBox></w:ffData>".into()
        } else {
            made
        }
    }

    fn start(&mut self) -> InlineObject {
        InlineObject::FieldStart { instr: self.instr.trim().to_string(), locked: false, dirty: false, form: self.form() }
    }

    fn object(&mut self, instr: String, result: String) -> InlineObject {
        InlineObject::Field { instr, result, locked: false, dirty: false, code: false, form: self.form() }
    }
}

impl Fields {
    pub(crate) fn none_open(&self) -> bool {
        self.open.is_empty()
    }

    /// Whether what is met goes straight into the text, not to a field.
    pub(crate) fn is_text(&self) -> bool {
        self.open.iter().all(|f| f.range || f.spilled)
    }

    /// Whether the text is a hyperlink's in a table of contents, which Word shows without the
    /// Hyperlink style.
    pub(crate) fn in_contents_link(&self) -> bool {
        let contents = self.open.iter().position(|f| f.range && name_is(&f.instr, "TOC"));
        contents.is_some_and(|i| self.open.iter().skip(i + 1).any(|f| f.result && name_is(&f.instr, "HYPERLINK")))
    }

    /// The innermost field, while its instruction is being read.
    pub(crate) fn form_slot(&mut self) -> Option<&mut String> {
        self.open.last_mut().filter(|f| self.ignored == 0 && !f.result).map(|f| &mut f.form)
    }

    pub(crate) fn begin(&mut self, props: CharProps, kind: u8) {
        if self.open.len() >= MAX_DEPTH || self.ignored > 0 {
            self.ignored += 1;
            return;
        }
        self.open.push(Field {
            instr: String::new(),
            kind,
            result: false,
            range: false,
            spilled: false,
            items: Vec::new(),
            props,
            form: String::new(),
            sizes: Vec::new(),
            control: None,
        });
    }

    /// Whether the innermost field is in the instruction of the one round it: then it only adds text
    /// to that instruction.
    fn in_instruction(&self) -> bool {
        let round = self.open.len().checked_sub(2).and_then(|i| self.open.get(i));
        round.is_some_and(|f| !f.spilled && !f.range && !f.result)
    }

    /// The innermost field shows control `id`.
    pub(crate) fn control_at(&mut self, id: u32) {
        if let Some(f) = self.open.last_mut().filter(|f| self.ignored == 0 && name_is(&f.instr, "CONTROL")) {
            f.control = Some(id);
        }
    }

    /// The control the next picture of the innermost field's result shows: its class and number.
    pub(crate) fn take_control(&mut self) -> Option<(String, u32)> {
        let f = self.open.last_mut().filter(|f| self.ignored == 0 && f.result)?;
        let id = f.control.take()?;
        Some((f.instr.split_whitespace().nth(1)?.to_string(), id))
    }

    pub(crate) fn separate(&mut self, pb: &mut ParaBuild) {
        if self.ignored > 0 {
            return;
        }
        let nested = self.in_instruction();
        let Some(f) = self.open.last_mut().filter(|f| !f.range) else { return };
        f.settle_name();
        f.result = true;
        if !f.spilled && !nested && is_range(&f.instr) {
            f.range = true;
            let (start, props) = (f.start(), f.props.clone());
            self.obj(pb, start, props);
        }
    }

    /// The innermost field ends; `lang` is the file's language, `locked` whether the field keeps what it shows.
    pub(crate) fn end(&mut self, pb: &mut ParaBuild, work: &Work, lang: Option<&str>, locked: bool) {
        if self.ignored > 0 {
            self.ignored -= 1;
            return;
        }
        let nested = self.in_instruction();
        let Some(mut f) = self.open.pop() else { return };
        if !f.result {
            f.settle_name();
        }
        if f.range {
            self.obj(pb, InlineObject::FieldEnd, f.props);
            return;
        }
        if f.spilled {
            return;
        }
        // TagCraft: as in the .docx reader, a date or time field shows today's.
        if !locked && f.form.is_empty() && f.items.iter().all(|(it, p)| matches!(it, Item::Text(_)) && (p.ins, p.del) == (f.props.ins, f.props.del)) {
            let shown: String = f.items.iter().map(|(it, _)| if let Item::Text(t) = it { t.as_str() } else { "" }).collect();
            let own = f.items.iter().find(|(it, _)| matches!(it, Item::Text(t) if !t.is_empty())).map_or(&f.props, |(_, p)| p).clone();
            if let Some(now) = word_shapes::dates::now(&f.instr, &shown, own.lang.as_deref().or(lang)) {
                f.items = vec![(Item::Text(now), own)];
                f.result = true;
            }
        }
        let target = if nested { None } else { hyperlink_target(&f.instr) };
        let (mut has_text, mut has_frame, mut tracked) = (false, false, false);
        for (item, p) in &f.items {
            match item {
                Item::Text(t) => has_text |= !t.is_empty(),
                Item::Obj(o) => {
                    has_text = true;
                    has_frame |= o.frame().is_some();
                }
            }
            tracked |= (p.ins, p.del) != (f.props.ins, f.props.del);
        }
        // A range with no result yet, or a link with no text to carry it.
        if (!f.result && !nested && is_range(&f.instr)) || (target.is_some() && !has_text) {
            let start = f.start();
            self.obj(pb, start, f.props.clone());
            self.obj(pb, InlineObject::FieldEnd, f.props);
            return;
        }
        if let Some(target) = target {
            // The target is copied into each run, and each copy is charged (#3708).
            for (item, mut p) in f.items {
                if p.link.is_none() && work.charge(target.len() as u64, Cost::LinkTarget) {
                    p.link = Some(target.clone());
                }
                self.item(pb, item, p);
            }
            return;
        }
        // TagCraft: as in the .docx reader, a result that is text of the paragraph stays that.
        let mixed = f.items.windows(2).any(|pair| pair[0].1 != pair[1].1);
        let shown: String = f.items.iter().map(|(item, _)| match item { Item::Text(t) => t.as_str(), Item::Obj(o) => o.plain_text() }).collect();
        let flows = f.form.is_empty() && word_shapes::codes::flows(&f.instr, &shown, mixed) && enclosure(&f).is_none();
        if !nested && (flows || tracked || has_frame) {
            let link = if flows { word_shapes::codes::link(&f.instr) } else { None };
            let start = f.start();
            self.obj(pb, start, f.props.clone());
            for (item, mut p) in f.items {
                if p.link.is_none() && link.as_ref().is_some_and(|l| work.charge(l.len() as u64, Cost::LinkTarget)) {
                    p.link.clone_from(&link);
                }
                self.item(pb, item, p);
            }
            self.obj(pb, InlineObject::FieldEnd, f.props);
            return;
        }
        let mut result = String::new();
        // The field is drawn as its result's first text is formatted, and where it has no result as
        // the character that begins it is.
        let mut props = None;
        for (item, p) in &f.items {
            let text = match item {
                Item::Text(t) => t.as_str(),
                Item::Obj(o) => o.plain_text(),
            };
            if !text.is_empty() {
                props = props.or(Some(p));
            }
            result.push_str(text);
        }
        let props = props.unwrap_or(&f.props).clone();
        let (instr, result) = match enclosure(&f) {
            Some(e) => (e.instr(), if result.is_empty() { e.text } else { result }),
            None => (f.instr.trim().to_string(), result),
        };
        let object = f.object(instr, result);
        if nested {
            if let Some(round) = self.open.last_mut() {
                word_shapes::codes::join(&mut round.instr, object.plain_text());
            }
            return;
        }
        self.obj(pb, object, props);
    }

    /// At a paragraph's end no field can keep its result: each goes into the text as it is, and what
    /// is left of its result follows as ordinary text.
    pub(crate) fn spill(&mut self, pb: &mut ParaBuild) {
        for f in self.open.iter_mut().filter(|f| !f.spilled && !f.range) {
            f.spilled = true;
            let instr = f.instr.trim().to_string();
            let object = f.object(instr, String::new());
            pb.push_obj(object, f.props.clone());
            for (item, p) in f.items.drain(..) {
                match item {
                    Item::Text(t) => pb.push_str(&t, p),
                    Item::Obj(o) => pb.push_obj(*o, p),
                }
            }
        }
    }

    fn item(&mut self, pb: &mut ParaBuild, item: Item, props: CharProps) {
        match item {
            Item::Text(t) => self.text(pb, &t, props),
            Item::Obj(o) => self.obj(pb, *o, props),
        }
    }

    /// The field that takes what is met now: the innermost one that is not in the text itself.
    fn sink(&mut self) -> Option<&mut Field> {
        self.open.iter_mut().rev().find(|f| !f.range && !f.spilled)
    }

    /// Text met at this place: a field's instruction or result, or the paragraph's own.
    pub(crate) fn text(&mut self, pb: &mut ParaBuild, text: &str, props: CharProps) {
        let Some(f) = self.sink() else { return pb.push_str(text, props) };
        if !f.result {
            if f.sizes.last().is_none_or(|(_, size)| *size != props.size) {
                f.sizes.push((f.instr.len(), props.size));
            }
            f.instr.push_str(text);
            return;
        }
        if let Some((Item::Text(t), last)) = f.items.last_mut()
            && *last == props
        {
            t.push_str(text);
        } else if f.items.len() < MAX_ITEMS {
            f.items.push((Item::Text(text.to_string()), props));
        }
    }

    /// An object met at this place. An instruction has no use for one but a field's text.
    pub(crate) fn obj(&mut self, pb: &mut ParaBuild, object: InlineObject, props: CharProps) {
        match self.sink() {
            Some(f) if f.result => {
                if f.items.len() < MAX_ITEMS {
                    f.items.push((Item::Obj(Box::new(object)), props));
                }
            }
            Some(_) => {}
            None => pb.push_obj(object, props),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MAX_WORK;

    fn read(text: &str) -> Vec<(String, Vec<InlineObject>, Vec<Option<String>>)> {
        read_as(text, 0)
    }

    /// The paragraphs of `text`, whose field marks are `{`, `|` and `}` and whose paragraphs end in
    /// `/`; the file says its fields are of `kind`.
    fn read_as(text: &str, kind: u8) -> Vec<(String, Vec<InlineObject>, Vec<Option<String>>)> {
        let (mut fields, mut pb, mut out) = (Fields::default(), ParaBuild::default(), Vec::new());
        let work = Work::new(MAX_WORK);
        for c in text.chars() {
            match c {
                '{' => fields.begin(CharProps::default(), kind),
                '|' => fields.separate(&mut pb),
                '}' => fields.end(&mut pb, &work, None, false),
                '/' => {
                    fields.spill(&mut pb);
                    let p = std::mem::take(&mut pb);
                    out.push((p.text, p.objects, p.runs.into_iter().map(|r| r.props.link).collect()));
                }
                c => fields.text(&mut pb, &c.to_string(), CharProps::default()),
            }
        }
        out
    }

    fn field(o: &InlineObject) -> (&str, &str) {
        match o {
            InlineObject::Field { instr, result, .. } => (instr, result),
            InlineObject::FieldStart { instr, .. } => (instr, "start"),
            InlineObject::FieldEnd => ("", "end"),
            _ => ("", "?"),
        }
    }

    #[test]
    fn a_table_of_contents_keeps_its_entries_as_paragraphs() {
        let paras = read("{TOC \\o|One\t{PAGEREF a|1}/{HYPERLINK \\l \"b\"|Two\t{PAGEREF b|2}}/}/");
        let texts: Vec<&str> = paras.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(texts, ["\u{FFFC}One\t\u{FFFC}", "Two\t\u{FFFC}", "\u{FFFC}"]);
        assert_eq!(paras[0].1.iter().map(field).collect::<Vec<_>>(), [("TOC \\o", "start"), ("PAGEREF a", "1")]);
        assert_eq!(field(&paras[1].1[0]), ("PAGEREF b", "2"));
        assert_eq!(paras[1].2, [Some("#b".to_string())]);
        assert_eq!(field(&paras[2].1[0]), ("", "end"));
    }

    #[test]
    fn a_form_field_without_its_data_stays_a_field() {
        let paras = read("{ FORMTEXT |Ann}{ FORMCHECKBOX }{PAGE|3}/");
        let forms: Vec<&str> = paras[0].1.iter().map(|o| if let InlineObject::Field { form, .. } = o { form.as_str() } else { "?" }).collect();
        assert!(forms[0].contains("<w:textInput>") && forms[1].contains("<w:checkBox>"));
        assert_eq!(forms[2], "");
        assert_eq!(field(&paras[0].1[0]), ("FORMTEXT", "Ann"));
    }

    #[test]
    fn a_field_in_an_instruction_adds_its_text_to_it() {
        let paras = read("{GOTOBUTTON b {PAGEREF b|7}}{IF {PAGE|2} = 2 \"yes\"|yes}/");
        assert_eq!(paras[0].1.iter().map(field).collect::<Vec<_>>(), [("GOTOBUTTON b 7", ""), ("IF 2 = 2 \"yes\"", "yes")]);
    }

    #[test]
    fn a_field_named_in_another_language_gets_its_english_name() {
        let first = |text: &str, kind: u8| field(&read_as(text, kind)[0].1[0]).0.to_string();
        assert_eq!(first("{ PAGINA  \\* MERGEFORMAT |1}/", 0x21), "PAGE  \\* MERGEFORMAT");
        assert_eq!(first("{ SEITE }/", 0x21), "PAGE");
        assert_eq!(first("{VERZEICHNIS \\o|x/}/", 0x0D), "TOC \\o");
        // an English name stays, and so do a kind that isn't known and a formula
        assert_eq!(first("{ref a|1}/", 0x21), "ref a");
        assert_eq!(first("{ SEITE }/", 0), "SEITE");
        assert_eq!(first("{ = 1 + 2 |3}/", 0x22), "= 1 + 2");
    }

    #[test]
    fn a_result_of_several_paragraphs_and_an_end_that_never_comes_lose_no_text() {
        let paras = read("{QUOTE x|first/second}third/{REF y|last/");
        let texts: Vec<&str> = paras.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(texts, ["\u{FFFC}first", "secondthird", "\u{FFFC}last"]);
        // ends with no begin are passed over
        assert_eq!(read("}a|b}/")[0].0, "ab");
    }
}
