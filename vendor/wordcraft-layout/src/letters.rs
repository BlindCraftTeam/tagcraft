//! TagCraft: what the runs of a Word file say of their letters besides the models' properties
//! ([`word_shapes::letters`]), put into properties the layout goes by.

use std::sync::Arc;

use word_shapes::letters::{Below, Fit, Letters, kerning, of_any_script};
use wordcraft_doc::para::Run;
use wordcraft_doc::props::CharProps;
use wordcraft_doc::{Block, Document, Paragraph};

/// Tables in tables this deep are left as they are.
const MAX_DEPTH: usize = 16;

/// Takes what the readers kept with the languages of `doc`'s runs and styles out of them: marks that
/// could be of any script are set in the East Asian font where the run says so and the font has them,
/// and the forms asked for go with the size kerning starts at. The width a run is made to fill and where
/// the line after a break goes stay there, for [`fit`] and [`breaks_below`].
pub fn settle(doc: &mut Document) {
    settle_styles(doc);
    // the paragraphs are changed with the rest of the document at hand
    let mut body = std::mem::take(&mut doc.body);
    let mut parts = std::mem::take(&mut doc.parts);
    walk(&mut body, doc, 0);
    parts.values_mut().for_each(|p| walk(&mut p.blocks, doc, 0));
    doc.body = body;
    doc.parts = parts;
}

fn kept(props: &CharProps) -> Option<Letters> {
    let kept = props.lang_bidi.as_ref().filter(|l| l.contains('\t'))?;
    Some(Letters::take(&mut Some(kept.clone())))
}

/// The width the run with these properties is made to fill.
pub(crate) fn fit(props: &CharProps) -> Option<Fit> {
    kept(props)?.fit
}

/// The line breaks of `p`, by their place in its text, after which the text goes on below the objects
/// beside it.
pub(crate) fn breaks_below(p: &Paragraph) -> Vec<(usize, Below)> {
    let mut found = Vec::new();
    for (range, props) in p.run_ranges() {
        let Some(below) = kept(props).map(|k| k.below).filter(|b| *b != Below::None) else { continue };
        let text = p.text.get(range.clone()).unwrap_or_default();
        found.extend(text.char_indices().filter(|(_, c)| matches!(c, '\n' | '\u{b}' | '\u{2028}')).map(|(at, _)| (range.start + at, below)));
    }
    found
}

/// A style's marks stay in its own font: only runs say otherwise.
fn settle_styles(doc: &mut Document) {
    let sheet = Arc::make_mut(&mut doc.styles);
    let forms = Letters::take(&mut sheet.default_chr.lang_bidi).forms;
    if forms != 0 {
        sheet.default_chr.kern = Some(kerning(sheet.default_chr.kern.unwrap_or(0.0), forms));
    }
    for at in 0..sheet.styles.len() {
        let forms = Letters::take(&mut sheet.styles[at].chr.lang_bidi).forms;
        if forms != 0 {
            let style = &sheet.styles[at];
            let kern = sheet.resolve_char(Some(&style.id), &style.chr).kern;
            sheet.styles[at].chr.kern = Some(kerning(kern, forms));
        }
    }
}

fn walk(blocks: &mut [Arc<Block>], doc: &Document, depth: usize) {
    for block in blocks {
        match &**block {
            Block::Para(p) if p.runs.iter().map(|r| &r.props).chain([&p.mark]).any(says) => {
                let changed = settled(p, doc);
                *block = Arc::new(Block::Para(changed));
            }
            Block::Table(_) if depth < MAX_DEPTH => {
                let Block::Table(t) = Arc::make_mut(block) else { continue };
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    walk(&mut cell.blocks, doc, depth + 1);
                }
            }
            _ => {}
        }
    }
}

fn says(props: &CharProps) -> bool {
    props.lang_bidi.as_ref().is_some_and(|l| Letters::take(&mut Some(l.clone())) != Letters::default())
}

fn settled(p: &Paragraph, doc: &Document) -> Paragraph {
    let mut p = p.clone();
    let style = p.props.style.clone();
    let settle = |props: &mut CharProps| {
        let letters = Letters::take(&mut props.lang_bidi);
        if letters.forms != 0 {
            let kern = doc.styles.resolve_char(style.as_deref(), props).kern;
            props.kern = Some(kerning(kern, letters.forms));
        }
        props.lang_bidi = Letters { fit: letters.fit, below: letters.below, ..Letters::default() }.keep(props.lang_bidi.take());
        letters.east_asian
    };
    settle(&mut p.mark);
    let mut runs = Vec::with_capacity(p.runs.len());
    let mut at = 0;
    for mut run in std::mem::take(&mut p.runs) {
        let east_asian = settle(&mut run.props);
        let text = p.text.get(at..at + run.len).unwrap_or_default();
        at += run.len;
        let face = (east_asian && text.contains(of_any_script))
            .then(|| crate::para::east_asian_face(doc, &doc.styles.resolve_char(style.as_deref(), &run.props)))
            .flatten();
        let Some(face) = face else {
            runs.push(run);
            continue;
        };
        let marks = CharProps { font: Some(face.family.to_string()), ..run.props.clone() };
        let mut left = run.len;
        for c in text.chars() {
            let props = if of_any_script(c) && face.covers(c) { &marks } else { &run.props };
            left -= c.len_utf8();
            match runs.last_mut() {
                Some(Run { len, props: last }) if last == props => *len += c.len_utf8(),
                _ => runs.push(Run { len: c.len_utf8(), props: props.clone() }),
            }
        }
        if left > 0 {
            runs.push(Run { len: left, props: run.props });
        }
    }
    p.runs = runs;
    p.touch();
    p
}
