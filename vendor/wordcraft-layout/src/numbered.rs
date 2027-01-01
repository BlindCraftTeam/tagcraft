//! TagCraft: numbers in the formats the document model writes as plain digits
//! ([`word_shapes::spelled`]), and list labels that show them.

use wordcraft_doc::numbering::{Counters, Level, NumberingIndex};
use wordcraft_doc::section::NumFormat;

/// `n` as Word writes it in `fmt`.
pub(crate) fn written(fmt: NumFormat, n: u32) -> String {
    word_shapes::spelled::write(fmt.ooxml(), n).unwrap_or_else(|| fmt.format(n))
}

/// The label `counters` just gave an item of list `num`, written again where a level it shows has one of
/// those formats. Legal numbering shows digits whatever the format.
pub(crate) fn label(counters: &Counters, numbering: &NumberingIndex<'_>, num: u32, (label, def): (String, Level)) -> (String, Level) {
    let spelled = |fmt: NumFormat| word_shapes::spelled::write(fmt.ooxml(), 1).is_some();
    let shown = wordcraft_doc::numbering::template_levels(&def.text);
    let format = |k: usize| numbering.level(num, u8::try_from(k).ok()?).map(|l| (l.format, l.start));
    if def.legal || !shown.iter().any(|k| format(*k).is_some_and(|(f, _)| spelled(f))) {
        return (label, def);
    }
    let values = counters.counted_values_indexed(numbering, num);
    // One pass over the template: a number written for one level is never taken for another's place.
    let mut out = String::new();
    let mut rest = def.text.chars().take(64).peekable();
    while let Some(c) = rest.next() {
        let level = if c == '%' { rest.peek().and_then(|d| d.to_digit(10)).filter(|d| *d > 0) } else { None };
        let Some(k) = level.map(|d| d as usize - 1) else {
            out.push(c);
            continue;
        };
        rest.next();
        let (fmt, start) = format(k).unwrap_or((NumFormat::Decimal, 1));
        out.push_str(&written(fmt, values.get(k).copied().flatten().unwrap_or(start)));
    }
    (out, def)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::numbering::{ListKind, Numbering};

    #[test]
    fn a_list_shows_hebrew_letters() {
        let mut numbering = Numbering::default();
        let num = numbering.add_list(ListKind::Numbered);
        let level = &mut numbering.abstracts[0].levels[0];
        *level = Level { format: NumFormat::Hebrew1, text: "(%1)".into(), start: 15, ..Level::default() };
        let index = NumberingIndex::new(&numbering);
        let mut counters = Counters::default();
        let mut next = || {
            let plain = counters.next_label_indexed(&index, num, 0).unwrap();
            label(&counters, &index, num, plain).0
        };
        assert_eq!([next(), next(), next()], ["(טו)", "(טז)", "(יז)"]);
    }
}
