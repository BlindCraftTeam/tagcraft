//! The colour of a Word file's automatic text: black, but white where it stands on a dark
//! background. The layout knows of the background a run has itself (its shading or highlight);
//! here the paragraph's shading and the table cell's are taken into account.

use std::sync::Arc;
use wordcraft_doc::styles::StyleSheet;
use wordcraft_doc::{Block, Document, Paragraph, Rgb, TextColor};

/// Tables in tables this deep are left as they are.
const MAX_DEPTH: usize = 16;
/// A background darker than this has white text on it: the layout's own rule for a run's shading.
const DARK: f32 = 100.0;

/// Makes the automatic text that stands on a dark paragraph or table cell white.
pub fn light_on_dark(doc: &mut Document) {
    let styles = doc.styles.clone();
    walk(&mut doc.body, &styles, None, 0);
    for part in doc.parts.values_mut() {
        // a text box may say itself what colour its automatic text has
        if part.body.auto_color.is_none() {
            walk(&mut part.blocks, &styles, None, 0);
        }
    }
}

/// `under`: the fill of the table cell the blocks are in.
fn walk(blocks: &mut [Arc<Block>], styles: &StyleSheet, under: Option<Rgb>, depth: usize) {
    for block in blocks {
        match &**block {
            Block::Para(p) => {
                if let Some(changed) = lightened(p, styles, under) {
                    *block = Arc::new(Block::Para(changed));
                }
            }
            Block::Table(_) if depth < MAX_DEPTH => {
                let Block::Table(t) = Arc::make_mut(block) else { continue };
                let style = t.props.style.as_deref().and_then(|id| styles.table_style(id));
                let header = t.props.look.header_row;
                for (at, row) in t.rows.iter_mut().enumerate() {
                    // what the table's style fills the row with, unless it also colours the text
                    let styled = style.as_ref().and_then(|s| {
                        let first = header && at == 0;
                        let fill = s.parts.header_fill.filter(|_| first).or(s.parts.fill);
                        let coloured = s.chr.color.is_some() || (first && s.parts.header_chr.color.is_some());
                        fill.filter(|_| !coloured)
                    });
                    for cell in &mut row.cells {
                        walk(&mut cell.blocks, styles, cell.props.shading.or(styled).or(under), depth + 1);
                    }
                }
            }
            Block::Table(_) => {}
        }
    }
}

/// The paragraph with its automatic text white, when there is such text on a dark background.
fn lightened(p: &Paragraph, styles: &StyleSheet, under: Option<Rgb>) -> Option<Paragraph> {
    let behind = styles.resolve_para(&p.props).shading.or(under)?;
    if behind.luma() >= DARK {
        return None;
    }
    let style = p.props.style.as_deref();
    let automatic = |props: &wordcraft_doc::CharProps| {
        let c = styles.resolve_char(style, props);
        c.color == TextColor::Auto && c.shading.is_none() && c.highlight.is_none()
    };
    let mut changed = p.clone();
    let mut any = false;
    for props in changed.runs.iter_mut().map(|r| &mut r.props).chain([&mut changed.mark]) {
        if automatic(props) {
            props.color = Some(TextColor::Rgb(Rgb::WHITE));
            any = true;
        }
    }
    any.then_some(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::{CharProps, Table};

    fn colour(d: &Document, block: usize) -> Option<TextColor> {
        let Block::Para(p) = &*d.body[block] else { panic!("no paragraph") };
        p.runs[0].props.color
    }

    #[test]
    fn automatic_text_on_a_dark_paragraph_is_white_and_chosen_colours_stay() {
        let mut d = Document::from_text("on black\nchosen\non a light grey\non its own white\nplain");
        let set = |d: &mut Document, at: usize, fill: u8, props: CharProps| {
            let Block::Para(p) = Arc::make_mut(&mut d.body[at]) else { panic!("no paragraph") };
            p.props.shading = Some(Rgb(fill, fill, fill));
            p.runs[0].props = props;
        };
        set(&mut d, 0, 0, CharProps::default());
        set(&mut d, 1, 0, CharProps { color: Some(TextColor::Rgb(Rgb(255, 0, 0))), ..Default::default() });
        set(&mut d, 2, 200, CharProps::default());
        set(&mut d, 3, 0, CharProps { shading: Some(Rgb::WHITE), ..Default::default() });
        light_on_dark(&mut d);
        assert_eq!(colour(&d, 0), Some(TextColor::Rgb(Rgb::WHITE)));
        assert_eq!(colour(&d, 1), Some(TextColor::Rgb(Rgb(255, 0, 0))));
        assert_eq!((colour(&d, 2), colour(&d, 3), colour(&d, 4)), (None, None, None));
    }

    #[test]
    fn automatic_text_in_a_dark_cell_is_white() {
        let mut d = Document::from_text("before");
        let mut t = Table::new(1, 2, 200.0);
        for (cell, fill) in t.rows[0].cells.iter_mut().zip([Rgb::BLACK, Rgb::WHITE]) {
            cell.props.shading = Some(fill);
            cell.blocks = Document::from_text("words").body;
        }
        d.body.push(Arc::new(Block::Table(t)));
        light_on_dark(&mut d);
        let Block::Table(t) = &*d.body[1] else { panic!("no table") };
        let of = |c: usize| match &*t.rows[0].cells[c].blocks[0] {
            Block::Para(p) => p.runs[0].props.color,
            Block::Table(_) => None,
        };
        assert_eq!((of(0), of(1)), (Some(TextColor::Rgb(Rgb::WHITE)), None));
    }
}
