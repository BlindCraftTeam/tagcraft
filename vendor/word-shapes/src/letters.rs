//! What a run says of its letters that the document models have no name for: that marks which could be
//! of any script are East Asian (`w:hint`, sprmCIdctHint), which of a font's own forms its digits
//! and letters take (Word 2010's `w14:numForm`, `w14:numSpacing`, `w14:cntxtAlts`, `w14:stylisticSets`),
//! how wide it is made (`w:fitText`, `w:tcFitText`, sprmCFitText), and which objects the line after a
//! line break goes below (`w:clear`, sprmCLbcCRJ).
//!
//! A reader keeps them behind the name of the run's right-to-left language ([`Letters::keep`]), the
//! pass before the layout takes them out again ([`Letters::take`]), and the forms go on to the shaper
//! as what is left over of the size kerning starts at ([`kerning`]).

/// Between the language and what is kept behind it: no language has it in its name.
const APART: char = '\t';
/// One step of the left-over part of a size.
const STEP: f32 = 1.0 / 4096.0;
/// The size kerning starts at in text without any: no text is as large.
const NEVER: f32 = 1637.0;
/// Word's stylistic sets.
const SETS: u16 = 20;

/// The width text is made to fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    /// In twentieths of a point; 0: as wide as the cell it is in.
    pub width: u32,
    /// Runs after each other with the same number fill the width together; one without fills it alone.
    pub id: Option<i32>,
}

/// The objects beside the text that the line after a line break goes below.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Below {
    /// None: it goes on beside them.
    #[default]
    None,
    Left,
    Right,
    All,
}

impl Below {
    /// By the number a .doc file has for it.
    pub fn numbered(n: u8) -> Self {
        match n {
            1 => Self::Left,
            2 => Self::Right,
            3 => Self::All,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Letters {
    /// Marks that could be of any script are set in the East Asian font.
    pub east_asian: bool,
    /// Which of the font's own forms are asked for: 0 for none.
    pub forms: u16,
    /// The width it fills.
    pub fit: Option<Fit>,
    /// Where the line after its line breaks goes on.
    pub below: Below,
}

impl Letters {
    /// Takes in what the element `name` of a .docx file's run says, with its `w14:val` or, for a
    /// stylistic set, its `w14:id`.
    pub fn read(&mut self, name: &str, value: &str) {
        let (at, wide, n) = match (name, value) {
            ("w14:numForm", "lining") => (0, 3, 1),
            ("w14:numForm", "oldStyle") => (0, 3, 2),
            ("w14:numSpacing", "proportional") => (2, 3, 1),
            ("w14:numSpacing", "tabular") => (2, 3, 2),
            ("w14:cntxtAlts", v) => (4, 3, if matches!(v, "0" | "false" | "off") { 2 } else { 1 }),
            ("w14:styleSet", v) => match v.parse() {
                Ok(n) if (1..=SETS).contains(&n) => (6, 31, n),
                _ => return,
            },
            _ => return,
        };
        self.forms = self.forms & !(wide << at) | n << at;
    }

    /// The language `language` with these kept behind it.
    pub fn keep(self, language: Option<String>) -> Option<String> {
        if self == Self::default() {
            return language;
        }
        let mut kept = format!("{}{APART}{}{APART}{}", language.unwrap_or_default(), u8::from(self.east_asian) | (self.below as u8) << 1, self.forms);
        if let Some(fit) = self.fit {
            kept.push_str(&format!("{APART}{}", fit.width));
            if let Some(id) = fit.id {
                kept.push_str(&format!("{APART}{id}"));
            }
        }
        Some(kept)
    }

    /// Takes what was kept behind a language out again.
    pub fn take(language: &mut Option<String>) -> Self {
        let Some((name, kept)) = language.as_deref().and_then(|l| l.split_once(APART)) else { return Self::default() };
        let mut kept = kept.split(APART);
        let first: u8 = kept.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let forms = kept.next().and_then(|f| f.parse().ok()).unwrap_or(0);
        let fit = kept.next().and_then(|w| w.parse().ok()).map(|width| Fit { width, id: kept.next().and_then(|id| id.parse().ok()) });
        let found = Self { east_asian: first & 1 != 0, forms, fit, below: Below::numbered(first >> 1) };
        *language = (!name.is_empty()).then(|| name.to_string());
        found
    }
}

/// The size kerning starts at, `from` (0: nowhere), with the forms asked for kept in it too.
pub fn kerning(from: f32, forms: u16) -> f32 {
    let from = if from > 0.0 { starts_at(from) } else { NEVER };
    from + f32::from(forms.min(2047)) * STEP
}

/// The size kerning starts at, without what is kept in it: Word gives it in half points.
pub fn starts_at(kern: f32) -> f32 {
    (kern * 2.0).floor() / 2.0
}

/// The OpenType features of the forms kept in the size kerning starts at, each on or off.
pub fn features(kern: f32) -> Vec<([u8; 4], bool)> {
    let forms = ((kern - starts_at(kern)) / STEP).round() as u16;
    let mut out = Vec::new();
    match forms & 3 {
        1 => out.push((*b"lnum", true)),
        2 => out.push((*b"onum", true)),
        _ => {}
    }
    match forms >> 2 & 3 {
        1 => out.push((*b"pnum", true)),
        2 => out.push((*b"tnum", true)),
        _ => {}
    }
    match forms >> 4 & 3 {
        1 => out.push((*b"calt", true)),
        2 => out.push((*b"calt", false)),
        _ => {}
    }
    match (forms >> 6) as u8 {
        n @ 1..=20 => out.push(([b's', b's', b'0' + n / 10, b'0' + n % 10], true)),
        _ => {}
    }
    out
}

/// Whether Word sets `c` in the East Asian font only where the run says so (ECMA-376 §17.3.2.26):
/// quotation marks, dashes, signs, Greek and Cyrillic letters.
pub fn of_any_script(c: char) -> bool {
    matches!(u32::from(c),
        0xA1 | 0xA4 | 0xA7 | 0xA8 | 0xAA | 0xAF..=0xB4 | 0xB6..=0xBA | 0xBC..=0xBF | 0xD7 | 0xF7
        | 0x2B0..=0x2FF | 0x370..=0x4FF | 0x2010..=0x2027 | 0x2030..=0x205E | 0x2070..=0x2BFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_behind_a_language_comes_out_again() {
        let mut l = Letters { east_asian: true, ..Letters::default() };
        for (name, value) in [("w14:numForm", "oldStyle"), ("w14:numSpacing", "tabular"), ("w14:cntxtAlts", "0"), ("w14:styleSet", "12"), ("w14:styleSet", "99")] {
            l.read(name, value);
        }
        for language in [None, Some("fa-IR".to_string())] {
            let mut kept = l.keep(language.clone());
            assert_eq!(Letters::take(&mut kept), l);
            assert_eq!(kept, language);
            assert_eq!(Letters::default().keep(language.clone()), language);
            assert_eq!(Letters::take(&mut kept), Letters::default());
        }
        for (id, below) in [(None, Below::All), (Some(-7), Below::Left)] {
            let fitted = Letters { fit: Some(Fit { width: 2400, id }), below, ..Letters::default() };
            let mut kept = fitted.keep(Some("ar-SA".to_string()));
            assert_eq!(Letters::take(&mut kept), fitted);
            assert_eq!(kept.as_deref(), Some("ar-SA"));
        }
        for from in [0.0, 1.0, 10.5, 1636.0] {
            let kern = kerning(from, l.forms);
            assert_eq!(starts_at(kern), if from > 0.0 { from } else { NEVER });
            assert_eq!(features(kern), [(*b"onum", true), (*b"tnum", true), (*b"calt", false), (*b"ss12", true)]);
            assert!(features(from).is_empty());
        }
    }
}
