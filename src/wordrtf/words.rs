//! What each control word of a rich text file does.

use super::shapes::Shape;
use super::story::{CellDef, RowDef};
use super::tables::{Letters, Para, decode, el, escaped};
use super::{Dest, End, Form, Level, List, OldList, Override, Picture, Reader, Round, Section, on};

/// Kinds of line and their names in a .docx.
pub const LINES: [(&str, &str); 27] = [
    ("brdrs", "single"),
    ("brdrth", "thick"),
    ("brdrhair", "single"),
    ("brdrdb", "double"),
    ("brdrdot", "dotted"),
    ("brdrdash", "dashed"),
    ("brdrdashsm", "dashSmallGap"),
    ("brdrdashd", "dotDash"),
    ("brdrdashdd", "dotDotDash"),
    ("brdrtriple", "triple"),
    ("brdrtnthsg", "thinThickSmallGap"),
    ("brdrthtnsg", "thickThinSmallGap"),
    ("brdrtnthtnsg", "thinThickThinSmallGap"),
    ("brdrtnthmg", "thinThickMediumGap"),
    ("brdrthtnmg", "thickThinMediumGap"),
    ("brdrtnthtnmg", "thinThickThinMediumGap"),
    ("brdrtnthlg", "thinThickLargeGap"),
    ("brdrthtnlg", "thickThinLargeGap"),
    ("brdrtnthtnlg", "thinThickThinLargeGap"),
    ("brdrwavy", "wave"),
    ("brdrwavydb", "doubleWave"),
    ("brdrdashdotstr", "dashDotStroked"),
    ("brdremboss", "threeDEmboss"),
    ("brdrengrave", "threeDEngrave"),
    ("brdroutset", "outset"),
    ("brdrinset", "inset"),
    ("brdrnone", "nil"),
];

const UNDER: [(&str, &str); 18] = [
    ("ul", "single"),
    ("uld", "dotted"),
    ("uldash", "dash"),
    ("uldashd", "dotDash"),
    ("uldashdd", "dotDotDash"),
    ("uldb", "double"),
    ("ulhwave", "wavyHeavy"),
    ("ulldash", "dashLong"),
    ("ulth", "thick"),
    ("ulthd", "dottedHeavy"),
    ("ulthdash", "dashedHeavy"),
    ("ulthdashd", "dashDotHeavy"),
    ("ulthdashdd", "dashDotDotHeavy"),
    ("ulthldash", "dashLongHeavy"),
    ("ululdbwave", "wavyDouble"),
    ("ulw", "words"),
    ("ulwave", "wave"),
    ("ulnone", ""),
];

/// Old ways of laying out that a document may ask for.
const COMPAT: [(&str, &str); 22] = [
    ("noextrasprl", "noExtraLineSpacing"),
    ("nocolbal", "noColumnBalance"),
    ("noultrlspc", "ulTrailSpace"),
    ("otblrul", "useSingleBorderforContiguousCells"),
    ("prcolbl", "printColBlack"),
    ("wraptrsp", "wrapTrailSpaces"),
    ("sprsspbf", "suppressSpBfAfterPgBrk"),
    ("sprstsp", "suppressTopSpacing"),
    ("sprsbsp", "suppressBottomSpacing"),
    ("sprslnsp", "suppressTopSpacingWP"),
    ("swpbdr", "swapBordersFacingPages"),
    ("truncatefontheight", "truncateFontHeightsLikeWP6"),
    ("lytprtmet", "usePrinterMetrics"),
    ("noleading", "noLeading"),
    ("notabind", "noTabHangInd"),
    ("cvmme", "convMailMergeEsc"),
    ("bdbfhdr", "printBodyTextBeforeHeader"),
    ("nospaceforul", "spaceForUL"),
    ("subfontbysize", "subFontBySize"),
    ("msmcap", "mwSmallCaps"),
    ("wpjst", "wpJustification"),
    ("wpsp", "wpSpaceWidth"),
];

/// Formats of numbers of notes: the end of their control word, and their name.
const NOTE_NUMBERS: [(&str, &str); 6] = [("nnar", "decimal"), ("nnalc", "lowerLetter"), ("nnauc", "upperLetter"), ("nnrlc", "lowerRoman"), ("nnruc", "upperRoman"), ("nnchi", "chicago")];

fn side(end: &str) -> Option<&'static str> {
    Some(match end {
        "t" => "top",
        "l" => "left",
        "b" => "bottom",
        "r" => "right",
        "h" => "insideH",
        "v" => "insideV",
        _ => return None,
    })
}

/// Groups whose words are not the document's: other forms of what is read, and marks for programs.
const OTHER: [&str; 33] = [
    "ftnsep", "ftnsepc", "ftncn", "aftnsep", "aftnsepc", "aftncn", "pntext", "listtext", "nonshppict", "shprslt", "nonesttables", "objclass", "objname", "objalias", "objsect", "template", "filetbl", "revtbl", "xe", "tc",
    "tcn", "rxe", "txe", "annotation", "atnauthor", "atnid", "panose", "fontemb", "keycode", "generator", "userprops", "xmlnstbl", "rsidtbl",
];

impl Reader<'_> {
    pub(super) fn word(&mut self, w: &str, p: Option<i32>) {
        let n = p.unwrap_or(0);
        match self.s.dest {
            Dest::Skip => {
                if w == "ud" {
                    // The same again in letters of every language: it goes where the whole pair was.
                    self.s.dest = self.states.len().checked_sub(2).map_or(Dest::Text, |k| self.states[k].dest);
                }
                return;
            }
            Dest::Object => {
                match w {
                    "result" => self.s.dest = Dest::Text,
                    "objdata" => self.s.dest = Dest::ObjectData,
                    "objocx" => self.object.kind = "ocx",
                    _ => {}
                }
                return;
            }
            Dest::ObjectData => return,
            Dest::Picture => return self.picture_word(w, n),
            Dest::FormField => return self.form_word(w, n),
            Dest::ShapeInst => return self.shape_word(w, n),
            Dest::Info => {
                match w {
                    "title" => self.capture(End::Info("title")),
                    "subject" => self.capture(End::Info("subject")),
                    "author" => self.capture(End::Info("author")),
                    "keywords" => self.capture(End::Info("keywords")),
                    "doccomm" => self.capture(End::Info("doccomm")),
                    _ => self.s.dest = Dest::Skip,
                }
                return;
            }
            Dest::OldList => return self.old_list_word(w, p),
            Dest::Colors => {
                match w {
                    "red" => self.color[0] = n,
                    "green" => self.color[1] = n,
                    "blue" => self.color[2] = n,
                    _ => {}
                }
                return;
            }
            Dest::Fonts | Dest::FontAlt => return self.font_word(w, n),
            Dest::Formula => return self.formula_word(w, p),
            Dest::Lists | Dest::Overrides => {
                if self.list_word(w, p) {
                    return;
                }
            }
            _ => {}
        }
        if OTHER.contains(&w) {
            self.s.dest = Dest::Skip;
            return;
        }
        if self.letters_word(w, p) || self.para_word(w, p) || self.line_word(w, n) {
            return;
        }
        if self.s.dest == Dest::Styles {
            match w {
                "s" => self.style.1 = n,
                "sbasedon" => self.style.2.based = (n != 222).then_some(n),
                "snext" => self.style.2.next = Some(n),
                "ts" | "tsrowd" | "ds" => self.style.0 = 2,
                _ => {}
            }
            return;
        }
        if self.group_word(w) || !matches!(self.s.dest, Dest::Text | Dest::Instruction | Dest::Words) {
            return;
        }
        if self.text_word(w, n) || self.s.dest == Dest::Words {
            return;
        }
        if self.table_word(w, p) {
            return;
        }
        // The text of a shape, a note or a header has no section of its own.
        let main = (self.stories.len() > 1).then(|| self.section.clone());
        let known = self.section_word(w, p);
        if let Some(main) = main {
            self.section = main;
        }
        if !known {
            self.document_word(w, p);
        }
    }

    fn picture_word(&mut self, w: &str, n: i32) {
        let p = &mut self.picture;
        match w {
            "pngblip" => p.kind = "png",
            "jpegblip" => p.kind = "jpeg",
            "emfblip" => p.kind = "emf",
            "wmetafile" => p.kind = "wmf",
            "dibitmap" => p.kind = "dib",
            "picw" => p.size.0 = n,
            "pich" => p.size.1 = n,
            "picwgoal" => p.goal.0 = n,
            "pichgoal" => p.goal.1 = n,
            "picscalex" => p.scale.0 = n,
            "picscaley" => p.scale.1 = n,
            "piccropl" => p.crop[0] = n,
            "piccropt" => p.crop[1] = n,
            "piccropr" => p.crop[2] = n,
            "piccropb" => p.crop[3] = n,
            "picprop" => {
                self.shapes.push(Shape::default());
                self.s.dest = Dest::ShapeInst;
                self.s.end = End::Prop;
            }
            "blipuid" => self.s.dest = Dest::Skip,
            _ => {}
        }
    }

    fn form_word(&mut self, w: &str, n: i32) {
        match w {
            "fftype" => self.form.kind = n,
            "ffres" => self.form.result = Some(n),
            "ffdefres" => self.form.given = Some(n),
            "ffmaxlen" => self.form.longest = n,
            "ffhps" => self.form.size = self.form.size.map(|_| n),
            "ffsize" => self.form.size = (n == 1).then_some(20),
            "ffprot" => self.form.locked = n != 0,
            "ffrecalc" => self.form.calc = n != 0,
            "ffname" => self.capture(End::Form("name")),
            "ffdeftext" => self.capture(End::Form("default")),
            "ffstattext" => self.capture(End::Form("status")),
            "ffhelptext" => self.capture(End::Form("help")),
            "ffl" => self.capture(End::Form("item")),
            "ffentrymcr" | "ffexitmcr" | "ffformat" => self.s.dest = Dest::Skip,
            _ => {}
        }
    }

    /// The words of a shape.
    fn shape_word(&mut self, w: &str, n: i32) {
        match w {
            "sp" => return,
            "sn" => {
                self.capture(End::ShapeName);
                return;
            }
            "sv" => {
                self.capture(End::ShapeValue);
                return;
            }
            "shp" | "shpgrp" => {
                self.begin_shape(w == "shpgrp");
                return;
            }
            "shptxt" | "dptxbxtext" => {
                self.begin_story(End::ShapeText);
                return;
            }
            "shprslt" => {
                self.s.dest = Dest::Skip;
                return;
            }
            _ => {}
        }
        let Some(s) = self.shapes.last_mut() else { return };
        let mut set = |name: &str, v: i64| {
            s.set.insert(name.into(), v.to_string());
        };
        match w {
            // The drawings of Word 6.
            "dprect" => set("shapeType", 1),
            "dproundr" => set("shapeType", 2),
            "dpellipse" => set("shapeType", 3),
            "dpline" => set("shapeType", 20),
            "dppolyline" => set("shapePath", 0),
            "dparc" => set("shapeType", 19),
            "dptxbx" => set("shapeType", 202),
            "dpfillpat" => set("fFilled", i64::from(n != 0)),
            "dplinehollow" => set("fLine", 0),
            "dplinedash" => set("lineDashing", 6),
            "dplinedot" => set("lineDashing", 5),
            "dplinew" => set("lineWidth", i64::from(n) * 635),
            "dpfillbgcr" | "dplinecor" | "dpfillbgcg" | "dplinecog" | "dpfillbgcb" | "dplinecob" => {
                let name = if w.starts_with("dpfill") { "fillColor" } else { "lineColor" };
                let by = match w.as_bytes()[w.len() - 1] {
                    b'r' => 0,
                    b'g' => 8,
                    _ => 16,
                };
                let was: i64 = s.set.get(name).and_then(|v| v.parse().ok()).unwrap_or(0);
                s.set.insert(name.into(), (was | i64::from(n & 255) << by).to_string());
            }
            "dpx" => s.at[0] = n,
            "dpy" => s.at[1] = n,
            "dpxsize" => s.at[2] = s.at[0].saturating_add(n),
            "dpysize" => s.at[3] = s.at[1].saturating_add(n),
            "dobxpage" | "shpbxpage" => s.across = "page",
            "dobxmargin" | "shpbxmargin" => s.across = "margin",
            "dobypage" | "shpbypage" => s.down = "page",
            "dobymargin" | "shpbymargin" => s.down = "margin",
            "dobxcolumn" | "shpbxcolumn" => s.across = "text",
            "dobypara" | "shpbypara" => s.down = "text",
            "dodhgt" => (s.z, s.behind) = (n, false),
            "shpz" => s.z = n,
            "dppolygon" => set("shapePath", 1),
            "dpptx" if s.points.len() < 10_000 => s.points.push((n, 0)),
            "dppty" => {
                if let Some(p) = s.points.last_mut() {
                    p.1 = n;
                }
            }
            "shpleft" => s.at[0] = n,
            "shptop" => s.at[1] = n,
            "shpright" => s.at[2] = n,
            "shpbottom" => s.at[3] = n,
            "shpwr" => s.wrap = n,
            "shpwrk" => s.sides = n,
            "shpfblwtxt" => s.behind = n != 0,
            _ => {}
        }
    }

    pub(super) fn begin_shape(&mut self, group: bool) {
        self.shapes.push(Shape { group, across: "text", down: "text", wrap: 3, ..Shape::default() });
        self.s.dest = Dest::ShapeInst;
        self.s.end = End::Shape;
    }

    fn old_list_word(&mut self, w: &str, p: Option<i32>) {
        let n = p.unwrap_or(0);
        let o = &mut self.old;
        match w {
            "pnlvlblt" => o.bullet = true,
            "pnlvl" => o.level = n,
            "pncard" => o.format = 6,
            "pndec" => o.format = 0,
            "pnucrm" => o.format = 1,
            "pnlcrm" => o.format = 2,
            "pnucltr" => o.format = 3,
            "pnlcltr" => o.format = 4,
            "pnord" => o.format = 5,
            "pnordt" => o.format = 7,
            "pnstart" => o.start = n,
            "pnf" => o.font = p,
            "ls" => o.format = -2,
            "pntxtb" => self.capture(End::OldText(true)),
            "pntxta" => self.capture(End::OldText(false)),
            _ => {}
        }
    }

    fn font_word(&mut self, w: &str, n: i32) {
        match w {
            "f" => {
                if !self.font.1.name.is_empty() {
                    self.keep_font();
                }
                self.font.0 = n;
            }
            "fcharset" => self.font.1.charset = n,
            "cpg" => self.font.1.page = Some(n),
            "froman" => self.font.1.family = "roman",
            "fswiss" => self.font.1.family = "swiss",
            "fmodern" => self.font.1.family = "modern",
            "fscript" => self.font.1.family = "script",
            "fdecor" => self.font.1.family = "decorative",
            "falt" => self.s.dest = Dest::FontAlt,
            _ if OTHER.contains(&w) => self.s.dest = Dest::Skip,
            "upr" => self.s.dest = Dest::Skip,
            _ => {}
        }
    }

    fn formula_word(&mut self, w: &str, p: Option<i32>) {
        // Settings that hold a word of their own.
        const VALUES: [&str; 28] = [
            "type", "chr", "begChr", "endChr", "sepChr", "pos", "vertJc", "baseJc", "limLoc", "grow", "degHide", "subHide", "supHide", "shp", "show", "transp", "zeroAsc", "zeroDesc", "zeroWid", "hideBot", "hideTop", "hideLeft", "hideRight",
            "strikeH", "strikeV", "opEmu", "aln", "count",
        ];
        match w.strip_prefix('m') {
            _ if w == "moMath" || w == "moMathPara" => {
                self.formula.push((w[1..].into(), String::new()));
                self.s.end = End::Formula;
            }
            Some("sty") => {
                let kind = ["p", "b", "i", "bi"].get(p.unwrap_or(2) as usize).unwrap_or(&"i");
                if let Some(f) = self.formula.last_mut() {
                    f.0 = format!("r>{kind}");
                }
            }
            Some("scr" | "nor" | "lit" | "brk") => {}
            Some(name) if self.s.end == End::Nothing && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) => {
                if VALUES.contains(&name) {
                    self.words.push(String::new());
                    self.s.in_formula_value = true;
                }
                self.formula.push((name.into(), String::new()));
                self.s.end = End::FormulaPart;
            }
            _ => {
                if OTHER.contains(&w) || w == "mctrlPr" {
                    self.s.dest = Dest::Skip;
                } else if !self.letters_word(w, p) {
                    self.text_word(w, p.unwrap_or(0));
                }
            }
        }
    }

    fn list_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let n = p.unwrap_or(0);
        let in_level = self.s.end == End::Level;
        match w {
            "list" => {
                self.lists.push(List::default());
                self.s.end = End::List;
            }
            "listoverride" => {
                self.over = Override::default();
                self.s.end = End::Override;
            }
            "lfolevel" => self.over.level += 1,
            "listlevel" => {
                self.level = Level { start: 1, ..Level::default() };
                self.s.letters = Letters::default();
                self.s.para = Para::default();
                self.s.end = End::Level;
            }
            "listpicture" => self.s.dest = Dest::ListPicture,
            "leveltext" | "levelnumbers" => {
                self.level_bytes.clear();
                self.s.dest = if w == "leveltext" { Dest::LevelText } else { Dest::LevelNumbers };
            }
            "listname" | "liststylename" => self.s.dest = Dest::Skip,
            "listsimple" => {
                if let Some(l) = self.lists.last_mut() {
                    l.simple = n != 0;
                }
            }
            "listid" if self.s.dest == Dest::Overrides => self.over.list = n,
            "listid" => {
                if let Some(l) = self.lists.last_mut() {
                    l.id = n;
                }
            }
            "ls" => self.over.n = n,
            "levelstartat" if in_level => self.level.start = n,
            "levelstartat" => self.over.starts.push((self.over.level.saturating_sub(1).min(8), n)),
            "levelnfc" | "levelnfcn" => self.level.format = n,
            "leveljc" | "leveljcn" => self.level.jc = n,
            "levelfollow" => self.level.follow = n,
            "levellegal" => self.level.legal = on(p),
            "levelnorestart" => self.level.no_restart = n != 0,
            "levelold" => self.level.old = (n != 0).then_some((0, 0)),
            "levelspace" => self.level.old = self.level.old.map(|o| (n, o.1)),
            "levelindent" => self.level.old = self.level.old.map(|o| (o.0, n)),
            "levelpicture" => self.level.picture = p,
            _ => return !in_level,
        }
        true
    }

    /// The words about how letters are set.
    fn letters_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let n = p.unwrap_or(0);
        if let Some((_, kind)) = UNDER.iter().find(|(u, _)| *u == w) {
            self.under(kind, if w == "ulnone" { Some(0) } else { p });
            return true;
        }
        let rtl = self.s.rtl;
        match w {
            "plain" => {
                self.s.letters = Letters { change: 0, ..Letters::default() };
                self.s.kind = None;
                self.s.rtl = false;
                self.s.font_now = None;
            }
            "f" | "af" => {
                let k = if rtl { 2 } else { self.s.kind.unwrap_or(0) };
                self.s.letters.fonts[k] = Some(n);
                if w == "f" {
                    self.s.font_now = Some(n);
                }
            }
            "fs" | "afs" => {
                let name = if rtl { "szCs" } else { "sz" };
                self.letter(name, el(name, p.unwrap_or(24).clamp(2, 3276)));
            }
            "b" | "ab" => self.toggle(if rtl { "bCs" } else { "b" }, p),
            "i" | "ai" => self.toggle(if rtl { "iCs" } else { "i" }, p),
            "rtlch" => {
                self.s.rtl = true;
                self.letter("rtl", "<w:rtl/>".into());
            }
            "ltrch" => {
                self.s.rtl = false;
                self.s.letters.set.remove("rtl");
            }
            "loch" | "hich" => self.s.kind = Some(0),
            "dbch" => self.s.kind = Some(1),
            "strike" => self.toggle("strike", p),
            "striked" => self.toggle("dstrike", p),
            "caps" => self.toggle("caps", p),
            "scaps" => self.toggle("smallCaps", p),
            "outl" => self.toggle("outline", p),
            "shad" => self.toggle("shadow", p),
            "embo" => self.toggle("emboss", p),
            "impr" => self.toggle("imprint", p),
            "noproof" => self.toggle("noProof", p),
            "v" => self.s.letters.hidden = on(p),
            "super" | "sub" if on(p) => self.letter("vertAlign", el("vertAlign", if w == "super" { "superscript" } else { "subscript" })),
            "super" | "sub" | "nosupersub" => {
                self.s.letters.set.remove("vertAlign");
            }
            "up" | "dn" => {
                let by = p.unwrap_or(6).saturating_mul(if w == "dn" { -1 } else { 1 });
                self.letter("position", el("position", by));
            }
            "expnd" => self.letter("spacing", el("spacing", n.saturating_mul(5))),
            "expndtw" => self.letter("spacing", el("spacing", n)),
            "kerning" => self.letter("kern", el("kern", n)),
            "charscalex" => self.letter("w", el("w", p.unwrap_or(100).clamp(1, 600))),
            "cf" => {
                let c = super::hex(&self.t, n);
                self.letter("color", el("color", c));
            }
            "ulc" => {
                let c = super::hex(&self.t, n);
                let kind = self.s.letters.set.get("u").and_then(|u| u.split('"').nth(1)).unwrap_or("none").to_string();
                self.letter("u", format!(r#"<w:u w:val="{kind}" w:color="{c}"/>"#));
            }
            "highlight" => match self.highlight(n) {
                Some(name) => self.letter("highlight", el("highlight", name)),
                None => {
                    self.s.letters.set.remove("highlight");
                }
            },
            "cb" | "chcbpat" => {
                let c = super::hex(&self.t, n);
                self.letter("shd", format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{c}"/>"#));
            }
            "cs" => {
                self.s.letters.style = p;
                if self.s.dest == Dest::Styles {
                    (self.style.0, self.style.1) = (1, n);
                }
            }
            "lang" | "langnp" => {
                *self.langs_said.entry(n).or_default() += 1;
                self.s.letters.langs[0] = Some(n).filter(|n| *n != 1024);
            }
            "langfe" | "langfenp" => self.s.letters.langs[1] = Some(n).filter(|n| *n != 1024),
            "alang" => self.s.letters.langs[2] = Some(n).filter(|n| *n != 1024),
            "accnone" => {
                self.s.letters.set.remove("em");
            }
            "accdot" => self.letter("em", el("em", "dot")),
            "acccomma" => self.letter("em", el("em", "comma")),
            "acccircle" => self.letter("em", el("em", "circle")),
            "accunderdot" => self.letter("em", el("em", "underDot")),
            "chbrdr" => {
                self.round = Round::Letters;
                self.letter("bdr", r#"<w:bdr w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#.into());
            }
            "fittext" if n > 0 => self.letter("fitText", el("fitText", n)),
            "revised" => self.s.letters.change = u8::from(on(p)),
            "deleted" => self.s.letters.change = if on(p) { 2 } else { 0 },
            "uc" => self.s.skip = n.clamp(0, 64) as usize,
            _ => return false,
        }
        true
    }

    /// The name of the marker nearest to colour `n`.
    fn highlight(&self, n: i32) -> Option<&'static str> {
        const PENS: [(&str, [i32; 3]); 16] = [
            ("black", [0, 0, 0]),
            ("blue", [0, 0, 255]),
            ("cyan", [0, 255, 255]),
            ("green", [0, 255, 0]),
            ("magenta", [255, 0, 255]),
            ("red", [255, 0, 0]),
            ("yellow", [255, 255, 0]),
            ("white", [255, 255, 255]),
            ("darkBlue", [0, 0, 128]),
            ("darkCyan", [0, 128, 128]),
            ("darkGreen", [0, 128, 0]),
            ("darkMagenta", [128, 0, 128]),
            ("darkRed", [128, 0, 0]),
            ("darkYellow", [128, 128, 0]),
            ("darkGray", [128, 128, 128]),
            ("lightGray", [192, 192, 192]),
        ];
        let c = usize::try_from(n).ok().filter(|n| *n > 0).and_then(|n| self.t.colors.get(n)).copied().flatten()?;
        PENS.iter().min_by_key(|(_, p)| (0..3).map(|k| (p[k] - i32::from(c[k])).pow(2)).sum::<i32>()).map(|p| p.0)
    }

    /// The words about how paragraphs are set.
    fn para_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let n = p.unwrap_or(0);
        let whole = |v: Option<i32>| i32::from(on(v));
        match w {
            "pard" => {
                self.s.para = Para::default();
                self.round = Round::None;
                self.tab = ("left", "");
            }
            "s" if self.s.dest != Dest::Styles => self.s.para.style = n,
            "ql" | "qr" | "qc" | "qj" | "qd" => {
                let to = match w {
                    "ql" => "left",
                    "qr" => "right",
                    "qc" => "center",
                    "qj" => "both",
                    _ => "distribute",
                };
                self.s.para.set.insert("jc", el("jc", to));
            }
            "li" | "lin" => drop(self.s.para.ind.insert("left", n)),
            "ri" | "rin" => drop(self.s.para.ind.insert("right", n)),
            "fi" => drop(self.s.para.ind.insert("firstLine", n)),
            "culi" => drop(self.s.para.ind.insert("leftChars", n)),
            "curi" => drop(self.s.para.ind.insert("rightChars", n)),
            "cufi" => drop(self.s.para.ind.insert("firstLineChars", n)),
            "sb" => drop(self.s.para.spacing.insert("before", n)),
            "sa" => drop(self.s.para.spacing.insert("after", n)),
            "sbauto" => drop(self.s.para.spacing.insert("beforeAutospacing", whole(p))),
            "saauto" => drop(self.s.para.spacing.insert("afterAutospacing", whole(p))),
            "lisb" => drop(self.s.para.spacing.insert("beforeLines", n)),
            "lisa" => drop(self.s.para.spacing.insert("afterLines", n)),
            "sl" => {
                self.s.para.line = (n != 0).then_some(n);
                self.s.para.multiple = false;
            }
            "slmult" => self.s.para.multiple = n == 1,
            "contextualspace" => self.para("contextualSpacing", p),
            "keep" => self.para("keepLines", p),
            "keepn" => self.para("keepNext", p),
            "pagebb" => self.para("pageBreakBefore", p),
            "noline" => self.para("suppressLineNumbers", p),
            "widctlpar" => self.para("widowControl", p),
            "nowidctlpar" => drop(self.s.para.set.insert("widowControl", el("widowControl", 0))),
            "hyphpar" if on(p) => drop(self.s.para.set.remove("suppressAutoHyphens")),
            "hyphpar" => self.para("suppressAutoHyphens", None),
            "nosnaplinegrid" => drop(self.s.para.set.insert("snapToGrid", el("snapToGrid", 0))),
            "nooverflow" => drop(self.s.para.set.insert("overflowPunct", el("overflowPunct", 0))),
            "nocwrap" => drop(self.s.para.set.insert("wordWrap", el("wordWrap", 0))),
            "aspalpha" => self.para("autoSpaceDE", p),
            "aspnum" => self.para("autoSpaceDN", p),
            "rtlpar" => self.para("bidi", None),
            "ltrpar" => self.para("bidi", Some(0)),
            "indmirror" => self.para("mirrorIndents", p),
            "faauto" | "fahang" | "facenter" | "faroman" | "favar" | "fafixed" => {
                let to = match w {
                    "fahang" => "top",
                    "facenter" => "center",
                    "faroman" => "baseline",
                    "favar" | "fafixed" => "bottom",
                    _ => "auto",
                };
                if to == "auto" {
                    self.s.para.set.remove("textAlignment");
                } else {
                    self.s.para.set.insert("textAlignment", el("textAlignment", to));
                }
            }
            "outlinelevel" => drop(self.s.para.set.insert("outlineLvl", el("outlineLvl", n))),
            "ls" => self.s.para.list = Some((n, self.s.para.list.map_or(0, |l| l.1))),
            "ilvl" => self.s.para.list = Some((self.s.para.list.map_or(0, |l| l.0), n.clamp(0, 8))),
            "intbl" => self.s.para.in_table = on(p),
            "itap" => {
                self.s.para.deep = n.clamp(0, 40) as usize;
                if n == 0 {
                    self.s.para.in_table = false;
                }
            }
            "tx" => {
                let (kind, fill) = std::mem::replace(&mut self.tab, ("left", ""));
                self.s.para.tabs.push((n, kind, fill));
            }
            "tb" => {
                self.s.para.tabs.push((n, "bar", ""));
                self.tab = ("left", "");
            }
            "tqr" => self.tab.0 = "right",
            "tqc" => self.tab.0 = "center",
            "tqdec" => self.tab.0 = "decimal",
            "tldot" => self.tab.1 = "dot",
            "tlmdot" => self.tab.1 = "middleDot",
            "tlhyph" => self.tab.1 = "hyphen",
            "tlul" => self.tab.1 = "underscore",
            "tlth" => self.tab.1 = "heavy",
            "shading" => self.s.para.shade.share = n,
            "cfpat" => self.s.para.shade.fore = p,
            "cbpat" => self.s.para.shade.back = p,
            _ => {
                if let Some(k) = pattern(w, "bg") {
                    self.s.para.shade.pattern = k;
                    return true;
                }
                return self.frame_word(w, n);
            }
        }
        true
    }

    fn frame_word(&mut self, w: &str, n: i32) -> bool {
        let f = &mut self.s.para.frame;
        let mut set = |k: &'static str, v: String| drop(f.insert(k, v));
        match w {
            "absw" => set("w", n.to_string()),
            "absh" if n != 0 => {
                set("h", n.saturating_abs().to_string());
                set("hRule", if n < 0 { "exact" } else { "atLeast" }.into());
            }
            "absh" => {}
            "phmrg" => set("hAnchor", "margin".into()),
            "phpg" => set("hAnchor", "page".into()),
            "phcol" => set("hAnchor", "text".into()),
            "pvmrg" => set("vAnchor", "margin".into()),
            "pvpg" => set("vAnchor", "page".into()),
            "pvpara" => set("vAnchor", "text".into()),
            "posx" | "posnegx" => set("x", n.to_string()),
            "posy" | "posnegy" => set("y", n.to_string()),
            "posxl" => set("xAlign", "left".into()),
            "posxc" => set("xAlign", "center".into()),
            "posxr" => set("xAlign", "right".into()),
            "posxi" => set("xAlign", "inside".into()),
            "posxo" => set("xAlign", "outside".into()),
            "posyt" => set("yAlign", "top".into()),
            "posyc" => set("yAlign", "center".into()),
            "posyb" => set("yAlign", "bottom".into()),
            "posyil" => set("yAlign", "inline".into()),
            "posyin" => set("yAlign", "inside".into()),
            "posyout" => set("yAlign", "outside".into()),
            "dxfrtext" | "dfrmtxtx" => set("hSpace", n.to_string()),
            "dfrmtxty" => set("vSpace", n.to_string()),
            "nowrap" => set("wrap", "notBeside".into()),
            "wraparound" => set("wrap", "around".into()),
            "wraptight" => set("wrap", "tight".into()),
            "wrapthrough" => set("wrap", "through".into()),
            "dropcapli" => set("lines", n.to_string()),
            "dropcapt" => set("dropCap", if n == 2 { "margin" } else { "drop" }.into()),
            _ => return false,
        }
        true
    }

    /// The words about lines: which are meant, and how they look.
    fn line_word(&mut self, w: &str, n: i32) -> bool {
        if let Some((_, kind)) = LINES.iter().find(|l| l.0 == w) {
            let thin = w == "brdrhair";
            self.line(|l| {
                l.kind = kind;
                if l.width == 0 {
                    l.width = if thin { 5 } else { 10 };
                }
            });
            return true;
        }
        let round = match w {
            "brdrt" => Round::Para("top"),
            "brdrb" => Round::Para("bottom"),
            "brdrl" => Round::Para("left"),
            "brdrr" => Round::Para("right"),
            "brdrbtw" => Round::Para("between"),
            "brdrbar" => Round::Para("bar"),
            "box" => Round::Box,
            "cldglu" => Round::Cell("tl2br"),
            "cldgll" => Round::Cell("tr2bl"),
            "pgbrdrt" => Round::Page("top"),
            "pgbrdrb" => Round::Page("bottom"),
            "pgbrdrl" => Round::Page("left"),
            "pgbrdrr" => Round::Page("right"),
            _ => match (w.strip_prefix("clbrdr").and_then(side), w.strip_prefix("trbrdr").and_then(side)) {
                (Some(s), _) => Round::Cell(s),
                (_, Some(s)) => Round::Row(s),
                _ => {
                    match w {
                        "brdrw" => self.line(|l| l.width = n),
                        "brsp" => self.line(|l| l.space = n),
                        "brdrcf" => self.line(|l| l.color = n),
                        "brdrsh" => self.line(|l| l.shadow = true),
                        "brdrnil" => self.line(|l| l.kind = "nil"),
                        // As the table has it.
                        "brdrtbl" => self.line(|l| l.kind = ""),
                        _ => return false,
                    }
                    return true;
                }
            },
        };
        self.round = round;
        true
    }

    /// The words that say what the group they begin is.
    fn group_word(&mut self, w: &str) -> bool {
        let story = matches!(self.s.dest, Dest::Text | Dest::Instruction);
        match w {
            "fonttbl" | "stylesheet" => {
                self.table_depth = self.states.len();
                self.s.dest = if w == "fonttbl" { Dest::Fonts } else { Dest::Styles };
            }
            "colortbl" => {
                self.color = [-1; 3];
                self.s.dest = Dest::Colors;
            }
            "listtable" => self.s.dest = Dest::Lists,
            "listoverridetable" => self.s.dest = Dest::Overrides,
            "info" => self.s.dest = Dest::Info,
            "upr" => self.s.dest = Dest::Skip,
            "background" => self.s.dest = Dest::Background,
            "shp" | "shpgrp" if story || self.s.dest == Dest::Background => self.begin_shape(w == "shpgrp"),
            "do" if story => {
                self.begin_shape(false);
                if let Some(s) = self.shapes.last_mut() {
                    s.behind = true;
                    s.set.insert("fFilled".into(), "0".into());
                }
            }
            "pict" => {
                self.picture = Picture::default();
                self.s.dest = Dest::Picture;
                self.s.end = End::Picture;
            }
            "object" => {
                self.object = Picture::default();
                self.s.dest = Dest::Object;
            }
            "header" | "headerr" => self.begin_story(End::Header("header", "default")),
            "headerl" => self.begin_story(End::Header("header", "even")),
            "headerf" => self.begin_story(End::Header("header", "first")),
            "footer" | "footerr" => self.begin_story(End::Header("footer", "default")),
            "footerl" => self.begin_story(End::Header("footer", "even")),
            "footerf" => self.begin_story(End::Header("footer", "first")),
            "footnote" => {
                self.note_end = false;
                self.begin_story(End::Note);
            }
            "bkmkstart" => self.capture(End::Mark(true)),
            "bkmkend" => self.capture(End::Mark(false)),
            "pn" => {
                self.old = OldList { format: -1, start: 1, ..OldList::default() };
                self.s.dest = Dest::OldList;
                self.s.end = End::OldList;
            }
            "nesttableprops" => {
                self.rows.push(self.row.clone());
                self.s.end = End::Nested;
            }
            "moMath" | "moMathPara" => {
                self.s.dest = Dest::Formula;
                self.formula.clear();
                self.formula_word(w, None);
            }
            "field" if story => {
                self.fields.push((0, false));
                self.s.end = End::Field;
            }
            "fldinst" if story => {
                self.s.dest = Dest::Instruction;
                self.put(r#"<w:fldChar w:fldCharType="begin"></w:fldChar>"#);
                let at = self.stories.last_mut().map_or(0, |s| s.mark(&self.s.para, &self.t));
                if let Some(f) = self.fields.last_mut() {
                    *f = (at, true);
                }
            }
            "fldrslt" if story => {
                self.s.dest = Dest::Text;
                if self.fields.last().is_some_and(|f| f.1) {
                    self.put(r#"<w:fldChar w:fldCharType="separate"/>"#);
                }
            }
            "formfield" => {
                self.form = Form::default();
                self.s.dest = Dest::FormField;
                self.s.end = End::FormField;
            }
            "defchp" | "defpap" | "datafield" => self.s.dest = Dest::Skip,
            _ => return false,
        }
        true
    }

    /// The words that stand for text.
    fn text_word(&mut self, w: &str, n: i32) -> bool {
        let sign = match w {
            "emdash" => "\u{2014}",
            "endash" => "\u{2013}",
            "emspace" => "\u{2003}",
            "enspace" => "\u{2002}",
            "qmspace" => "\u{2005}",
            "bullet" => "\u{2022}",
            "lquote" => "\u{2018}",
            "rquote" => "\u{2019}",
            "ldblquote" => "\u{201C}",
            "rdblquote" => "\u{201D}",
            "ltrmark" => "\u{200E}",
            "rtlmark" => "\u{200F}",
            "zwj" => "\u{200D}",
            "zwnj" => "\u{200C}",
            "zwbo" => "\u{200B}",
            "zwnbo" => "\u{2060}",
            _ => "",
        };
        if !sign.is_empty() {
            self.say(sign);
            return true;
        }
        if self.s.dest != Dest::Text {
            if matches!(w, "tab" | "par" | "line") {
                self.say(" ");
            }
            return false;
        }
        let deep = self.deep();
        match w {
            "par" => self.end_para(""),
            "sect" => {
                let end = self.section_xml();
                self.end_para(&end);
                self.section.parts.clear();
                self.page.remove("restart");
            }
            "tab" => self.put("<w:tab/>"),
            "line" => self.put("<w:br/>"),
            "lbr" => {
                let clear = ["none", "left", "right", "all"].get(n as usize).unwrap_or(&"none");
                self.put(&format!(r#"<w:br w:clear="{clear}"/>"#));
            }
            "page" => self.put(r#"<w:br w:type="page"/>"#),
            // a part of a master document: the file of this number
            "subdocument" => {
                if let Some(file) = files(self.b, self.ansi).get(&n) {
                    self.between(&format!(r#"<w:bookmarkStart w:id="part{n}" w:name="{}{}"/>"#, crate::wordparts::MARK, escaped(file)));
                }
            }
            "column" => self.put(r#"<w:br w:type="column"/>"#),
            "cell" => self.end_cell(1),
            "nestcell" => self.end_cell(deep),
            "row" => self.end_row(1),
            "nestrow" => self.end_row(deep),
            "chpgn" => self.small_field("PAGE"),
            "sectnum" => self.small_field("SECTION"),
            "chdate" | "chdpl" | "chdpa" => self.small_field("DATE"),
            "chtime" => self.small_field("TIME"),
            "chftn" => {
                if self.stories.len() > 1 && self.states.iter().any(|s| s.end == End::Note) || self.s.end == End::Note {
                    self.put(if self.note_end { "<w:endnoteRef/>" } else { "<w:footnoteRef/>" });
                } else {
                    self.auto_mark = true;
                }
            }
            "ftnalt" => self.note_end = true,
            _ => return false,
        }
        true
    }

    fn small_field(&mut self, what: &str) {
        for x in [r#"<w:fldChar w:fldCharType="begin"/>"#.to_string(), format!(r#"<w:instrText xml:space="preserve"> {what} </w:instrText>"#), r#"<w:fldChar w:fldCharType="separate"/>"#.into(), "<w:t>1</w:t>".into(), r#"<w:fldChar w:fldCharType="end"/>"#.into()] {
            self.put(&x);
        }
    }

    fn end_cell(&mut self, deep: usize) {
        if let Some(story) = self.stories.last_mut() {
            story.end_cell(deep, &self.s.para, &self.s.letters, &self.t);
        }
    }

    fn end_row(&mut self, deep: usize) {
        if let Some(story) = self.stories.last_mut() {
            let row = if self.row.cells.is_empty() { &self.row_before } else { &self.row };
            story.end_row(deep, row, &self.t);
        }
    }

    /// The words that say how a row of a table is.
    fn table_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let n = p.unwrap_or(0);
        let r = &mut self.row;
        match w {
            "trowd" => {
                // Some programs say what the cells are before the row begins.
                if !r.cells.is_empty() {
                    self.row_before = r.clone();
                }
                *r = RowDef::default();
            }
            "cellx" => {
                let mut c = std::mem::take(&mut r.next);
                c.right = n;
                if r.cells.len() < 500 {
                    r.cells.push(c);
                }
                r.next = CellDef::default();
            }
            "trgaph" => r.gap = n,
            "trleft" => r.left = n,
            "trrh" => r.height = n,
            "trhdr" => r.header = on(p),
            "trkeep" => r.whole = on(p),
            "trql" => r.align = "left",
            "trqc" => r.align = "center",
            "trqr" => r.align = "right",
            "rtlrow" => r.rtl = true,
            "ltrrow" => r.rtl = false,
            "trautofit" => r.auto = n != 0,
            "tblind" => r.indent = p,
            "trftsWidth" => r.width.0 = n,
            "trwWidth" => r.width.1 = n,
            "trspdl" => r.apart = n,
            "trpaddl" => drop(r.pads.insert("left", n)),
            "trpaddr" => drop(r.pads.insert("right", n)),
            "trpaddt" => drop(r.pads.insert("top", n)),
            "trpaddb" => drop(r.pads.insert("bottom", n)),
            "tabsnoovrlp" => r.no_overlap = on(p),
            "tphpg" => drop(r.place.insert("horzAnchor", "page".into())),
            "tphmrg" => drop(r.place.insert("horzAnchor", "margin".into())),
            "tphcol" => drop(r.place.insert("horzAnchor", "text".into())),
            "tpvpg" => drop(r.place.insert("vertAnchor", "page".into())),
            "tpvmrg" => drop(r.place.insert("vertAnchor", "margin".into())),
            "tpvpara" => drop(r.place.insert("vertAnchor", "text".into())),
            "tposx" | "tposnegx" => drop(r.place.insert("tblpX", n.to_string())),
            "tposy" | "tposnegy" => drop(r.place.insert("tblpY", n.to_string())),
            "tposxl" => drop(r.place.insert("tblpXSpec", "left".into())),
            "tposxc" => drop(r.place.insert("tblpXSpec", "center".into())),
            "tposxr" => drop(r.place.insert("tblpXSpec", "right".into())),
            "tposxi" => drop(r.place.insert("tblpXSpec", "inside".into())),
            "tposxo" => drop(r.place.insert("tblpXSpec", "outside".into())),
            "tposyt" => drop(r.place.insert("tblpYSpec", "top".into())),
            "tposyc" => drop(r.place.insert("tblpYSpec", "center".into())),
            "tposyb" => drop(r.place.insert("tblpYSpec", "bottom".into())),
            "tdfrmtxtLeft" => drop(r.place.insert("leftFromText", n.to_string())),
            "tdfrmtxtRight" => drop(r.place.insert("rightFromText", n.to_string())),
            "tdfrmtxtTop" => drop(r.place.insert("topFromText", n.to_string())),
            "tdfrmtxtBottom" => drop(r.place.insert("bottomFromText", n.to_string())),
            "clmgf" => r.next.merge = 1,
            "clmrg" => r.next.merge = 2,
            "clvmgf" => r.next.down = 1,
            "clvmrg" => r.next.down = 2,
            "clvertalt" => r.next.align = "top",
            "clvertalc" => r.next.align = "center",
            "clvertalb" => r.next.align = "bottom",
            "cltxlrtb" => r.next.flow = "",
            "cltxtbrl" => r.next.flow = "tbRl",
            "cltxbtlr" => r.next.flow = "btLr",
            "cltxlrtbv" => r.next.flow = "lrTbV",
            "cltxtbrlv" => r.next.flow = "tbRlV",
            "clcbpat" => r.next.shade.back = p,
            "clcfpat" => r.next.shade.fore = p,
            "clshdng" => r.next.shade.share = n,
            // The same, as newer Words say it beside a table's style.
            "clcbpatraw" if r.next.shade.back.is_none() => r.next.shade.back = p,
            "clcfpatraw" if r.next.shade.fore.is_none() => r.next.shade.fore = p,
            "clshdngraw" if r.next.shade.share == 0 => r.next.shade.share = n,
            "clcbpatraw" | "clcfpatraw" | "clshdngraw" => {}
            "clNoWrap" => r.next.no_wrap = true,
            "clFitText" => r.next.fit = true,
            "clftsWidth" => r.next.width.0 = n,
            "clwWidth" => r.next.width.1 = n,
            // Word itself writes the left and the top one under each other's name.
            "clpadl" => drop(r.next.pads.insert("top", n)),
            "clpadt" => drop(r.next.pads.insert("left", n)),
            "clpadr" => drop(r.next.pads.insert("right", n)),
            "clpadb" => drop(r.next.pads.insert("bottom", n)),
            _ => match pattern(w, "clbg") {
                Some(k) => r.next.shade.pattern = k,
                None => return false,
            },
        }
        true
    }

    fn section_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let n = p.unwrap_or(0);
        let flag = i32::from(on(p));
        let s = &mut self.section;
        let mut set = |k: &'static str, v: i32| {
            s.set.insert(k, v);
        };
        match w {
            "sectd" => {
                let parts = std::mem::take(&mut s.parts);
                *s = Section { parts, ..Section::default() };
            }
            "pgwsxn" => set("w", n),
            "pghsxn" => set("h", n),
            "marglsxn" => set("left", n),
            "margrsxn" => set("right", n),
            "margtsxn" => set("top", n),
            "margbsxn" => set("bottom", n),
            "guttersxn" => set("gutter", n),
            "headery" => set("header", n),
            "footery" => set("footer", n),
            "lndscpsxn" => set("wide", flag),
            "sbknone" => s.start = "continuous",
            "sbkcol" => s.start = "nextColumn",
            "sbkpage" => s.start = "nextPage",
            "sbkeven" => s.start = "evenPage",
            "sbkodd" => s.start = "oddPage",
            "cols" => set("cols", n),
            "colsx" => set("colGap", n),
            "colno" => {
                s.col = (n.clamp(1, 45) - 1) as usize;
                if s.cols.len() <= s.col {
                    s.cols.resize(s.col + 1, (0, 0));
                }
            }
            "colw" => {
                if let Some(c) = s.cols.get_mut(s.col) {
                    c.0 = n;
                }
            }
            "colsr" => {
                if let Some(c) = s.cols.get_mut(s.col) {
                    c.1 = n;
                }
            }
            "linebetcol" => set("colLine", flag),
            "titlepg" => s.title = on(p),
            "pgnstarts" => set("pageStart", n),
            "pgnrestart" => set("restart", 1),
            "pgncont" => set("restart", 0),
            "pgndec" => set("pageFormat", 0),
            "pgnucrm" => set("pageFormat", 1),
            "pgnlcrm" => set("pageFormat", 2),
            "pgnucltr" => set("pageFormat", 3),
            "pgnlcltr" => set("pageFormat", 4),
            "vertalt" => set("vAlign", 0),
            "vertalc" => set("vAlign", 1),
            "vertalj" => set("vAlign", 2),
            "vertal" | "vertalb" => set("vAlign", 3),
            "linemod" => set("lineBy", n),
            "linestarts" => set("lineStart", n),
            "linex" => set("lineApart", n),
            "lineppage" => set("lineRestart", 0),
            "linerestart" => set("lineRestart", 1),
            "linecont" => set("lineRestart", 2),
            "stextflow" => set("flow", n),
            "rtlsect" => set("rtl", 1),
            "ltrsect" => set("rtl", 0),
            "sectlinegrid" => set("gridLine", n),
            "sectexpand" => set("gridChar", n),
            "sectspecifyl" => s.grid = "lines",
            "sectspecifycl" => s.grid = "linesAndChars",
            "sectspecifygen" => s.grid = "snapToChars",
            "sectdefaultcl" => s.grid = "",
            "pgbrdropt" => {
                s.lines_on = n & 7;
                s.lines_from_page = n >> 5 & 7 != 0;
            }
            _ => {
                let (end, rest) = match (w.strip_prefix("saftn"), w.strip_prefix("sftn")) {
                    (Some(r), _) => (true, r),
                    (_, Some(r)) => (false, r),
                    _ => return false,
                };
                let to = if end { &mut s.end_set } else { &mut s.note_set };
                return note_word(to, rest, n);
            }
        }
        true
    }

    fn document_word(&mut self, w: &str, p: Option<i32>) {
        let n = p.unwrap_or(0);
        if let Some((_, name)) = COMPAT.iter().find(|c| c.0 == w).filter(|_| on(p)) {
            self.compat.push((*name).into());
            return;
        }
        let flag = i32::from(on(p));
        match w {
            "ansicpg" => self.ansi = n,
            "mac" => self.ansi = 10_000,
            "pc" => self.ansi = 437,
            "pca" => self.ansi = 850,
            "deff" => self.plain_font = p,
            "deflang" => self.plain_lang = p,
            "paperw" => drop(self.page.insert("w", n)),
            "paperh" => drop(self.page.insert("h", n)),
            "margl" => drop(self.page.insert("left", n)),
            "margr" => drop(self.page.insert("right", n)),
            "margt" => drop(self.page.insert("top", n)),
            "margb" => drop(self.page.insert("bottom", n)),
            "gutter" => drop(self.page.insert("gutter", n)),
            "rtlgutter" => drop(self.page.insert("rtlGutter", 1)),
            "landscape" => drop(self.page.insert("wide", flag)),
            "pgnstart" => {
                self.page.insert("pageStart", n);
                self.page.insert("restart", 1);
            }
            "widowctrl" => self.widows = on(p),
            "facingp" => self.setting("evenAndOddHeaders", "<w:evenAndOddHeaders/>".into()),
            "margmirror" => self.setting("mirrorMargins", "<w:mirrorMargins/>".into()),
            "gutterprl" => self.setting("gutterAtTop", "<w:gutterAtTop/>".into()),
            "deftab" => self.setting("defaultTabStop", el("defaultTabStop", n)),
            "hyphauto" => self.setting("autoHyphenation", el("autoHyphenation", flag)),
            "hyphhotz" => self.setting("hyphenationZone", el("hyphenationZone", n)),
            "hyphconsec" => self.setting("consecutiveHyphenLimit", el("consecutiveHyphenLimit", n)),
            "hyphcaps" => self.setting("doNotHyphenateCaps", el("doNotHyphenateCaps", 1 - flag)),
            _ => {
                let (end, rest) = match (w.strip_prefix("aftn"), w.strip_prefix("ftn")) {
                    (Some(r), _) => (true, r),
                    (_, Some(r)) => (false, r),
                    _ if w == "aenddoc" || w == "aendnotes" => (true, w),
                    _ if w == "enddoc" || w == "endnotes" => (false, w),
                    _ => return,
                };
                let mut set = std::mem::take(if end { &mut self.end_set } else { &mut self.note_set });
                note_word(&mut set, rest, n);
                let tag = if end { "endnotePr" } else { "footnotePr" };
                let inner: String = ["pos", "numFmt", "numStart", "numRestart"].iter().filter_map(|k| set.get(k).map(String::as_str)).collect();
                if !inner.is_empty() {
                    self.setting(tag, format!("<w:{tag}>{inner}</w:{tag}>"));
                }
                *(if end { &mut self.end_set } else { &mut self.note_set }) = set;
            }
        }
    }
}

/// How notes are numbered and where they stand.
fn note_word(to: &mut std::collections::BTreeMap<&'static str, String>, w: &str, n: i32) -> bool {
    if let Some((_, f)) = NOTE_NUMBERS.iter().find(|f| f.0 == w) {
        to.insert("numFmt", el("numFmt", f));
        return true;
    }
    let (k, v) = match w {
        "tj" => ("pos", el("pos", "beneathText")),
        "bj" => ("pos", el("pos", "pageBottom")),
        "aenddoc" | "enddoc" => ("pos", el("pos", "docEnd")),
        "aendnotes" | "endnotes" => ("pos", el("pos", "sectEnd")),
        "start" => ("numStart", el("numStart", n)),
        "rstpg" => ("numRestart", el("numRestart", "eachPage")),
        "restart" => ("numRestart", el("numRestart", "eachSect")),
        "rstcont" => ("numRestart", el("numRestart", "continuous")),
        _ => return false,
    };
    to.insert(k, v);
    true
}

/// The pattern a word names after `before`.
fn pattern(w: &str, before: &str) -> Option<&'static str> {
    Some(match w.strip_prefix(before)? {
        "horiz" => "thinHorzStripe",
        "vert" => "thinVertStripe",
        "fdiag" => "thinReverseDiagStripe",
        "bdiag" => "thinDiagStripe",
        "cross" => "thinHorzCross",
        "dcross" => "thinDiagCross",
        "dkhoriz" | "dkhor" => "horzStripe",
        "dkvert" => "vertStripe",
        "dkfdiag" => "reverseDiagStripe",
        "dkbdiag" => "diagStripe",
        "dkcross" => "horzCross",
        "dkdcross" => "diagCross",
        _ => return None,
    })
}

/// The names of the files the document refers to (`\\filetbl`), by their numbers, each from where its
/// path begins in the folder of the document if it says so.
fn files(b: &[u8], page: i32) -> std::collections::HashMap<i32, String> {
    let mut out = std::collections::HashMap::new();
    let table = br"{\*\filetbl";
    let Some(start) = b.windows(table.len()).position(|w| w == table) else { return out };
    let (mut number, mut relative, mut name, mut depth) = (None, 0, Vec::new(), 0);
    let mut at = start;
    while let Some(&c) = b.get(at) {
        at += 1;
        match c {
            b'{' => depth += 1,
            b'}' => {
                let text = decode(page, &name);
                let text = text.trim().trim_end_matches(';');
                if let (Some(n), false) = (number.take(), text.is_empty()) {
                    out.insert(n, text.get(relative..).filter(|t| !t.is_empty()).unwrap_or(text).to_string());
                }
                (relative, depth) = (0, depth - 1);
                name.clear();
                if depth == 0 {
                    break;
                }
            }
            b'\\' => match b.get(at) {
                Some(b'\'') => {
                    let code = b.get(at + 1..at + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                    name.extend(code);
                    at += 3;
                }
                Some(c) if !c.is_ascii_alphabetic() => {
                    if *c != b'*' {
                        name.push(*c);
                    }
                    at += 1;
                }
                _ => {
                    let letters = b[at..].iter().take_while(|c| c.is_ascii_alphabetic()).count();
                    let word = &b[at..at + letters];
                    at += letters;
                    let digits = b[at..].iter().take_while(|c| c.is_ascii_digit()).count();
                    let value = std::str::from_utf8(&b[at..at + digits]).ok().and_then(|d| d.parse::<i32>().ok());
                    at += digits + usize::from(b.get(at + digits) == Some(&b' '));
                    match word {
                        b"fid" => number = value,
                        b"frelative" => relative = value.unwrap_or(0) as usize,
                        _ => {}
                    }
                }
            },
            b'\r' | b'\n' => {}
            c => name.push(c),
        }
    }
    out
}
