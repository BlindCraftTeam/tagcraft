//! What tracked changes took out of a Word file, left out of its pages as Word leaves it out once the
//! changes are accepted: whole paragraphs, table rows, columns and tables. The layout hides deleted
//! words by itself.

use std::sync::Arc;
use wordcraft_doc::props::VMerge;
use wordcraft_doc::table::{Cell, Row};
use wordcraft_doc::{Block, Document, Paragraph, Table};

const DEEPEST: usize = 32;

/// Leaves the deleted parts out of the body, the headers, the notes and the text boxes.
pub fn leave_out(doc: &mut Document) {
    if blocks_lose_any(&doc.body, 0) {
        settle(&mut doc.body, 0);
    }
    for part in doc.parts.values_mut() {
        if blocks_lose_any(&part.blocks, 0) {
            settle(&mut part.blocks, 0);
        }
    }
}

/// A paragraph deleted whole, its mark with it.
fn paragraph_gone(p: &Paragraph) -> bool {
    p.mark.del.is_some() && p.section.is_none() && p.runs.iter().all(|r| r.len == 0 || r.props.del.is_some())
}

/// A cell of only deleted paragraphs: Word deletes a cell's last mark with the cell alone, or moves both,
/// and the reader marks what is in a deleted row or cell.
fn cell_gone(cell: &Cell) -> bool {
    let gone = |b: &Arc<Block>| matches!(&**b, Block::Para(p) if p.mark.del.is_some());
    !cell.blocks.is_empty() && cell.blocks.iter().all(gone)
}

fn row_gone(row: &Row) -> bool {
    !row.cells.is_empty() && row.cells.iter().all(cell_gone)
}

fn blocks_lose_any(blocks: &[Arc<Block>], depth: usize) -> bool {
    blocks.iter().any(|b| match &**b {
        Block::Para(p) => paragraph_gone(p),
        Block::Table(t) => {
            depth < DEEPEST
                && t.rows.iter().flat_map(|r| &r.cells).any(|c| cell_gone(c) || blocks_lose_any(&c.blocks, depth + 1))
        }
    })
}

fn settle(blocks: &mut Vec<Arc<Block>>, depth: usize) {
    for b in blocks.iter_mut() {
        let loses = matches!(&**b, Block::Table(_)) && depth < DEEPEST && blocks_lose_any(std::slice::from_ref(b), depth);
        if let (true, Block::Table(t)) = (loses, Arc::make_mut(b)) {
            settle_table(t, depth);
        }
    }
    let mut k = 0;
    while k < blocks.len() {
        // The text after a deleted paragraph takes its place, so there has to be some.
        let gone = match &*blocks[k] {
            Block::Para(p) => paragraph_gone(p) && blocks.get(k + 1).is_some_and(|b| matches!(&**b, Block::Para(_))),
            Block::Table(t) => t.rows.is_empty() && blocks.len() > 1,
        };
        if gone {
            blocks.remove(k);
        } else {
            k += 1;
        }
    }
}

fn settle_table(t: &mut Table, depth: usize) {
    // A cell going on from a deleted one above it is the first of its column now.
    let mut starts: Vec<usize> = Vec::new();
    t.rows.retain_mut(|row| {
        let gone = row_gone(row);
        let mut column = row.first_grid();
        let mut open = Vec::new();
        for cell in &mut row.cells {
            let above = starts.contains(&column);
            match cell.props.vmerge {
                VMerge::Restart if gone => open.push(column),
                VMerge::Continue if gone && above => open.push(column),
                VMerge::Continue if above => cell.props.vmerge = VMerge::Restart,
                _ => {}
            }
            column += cell.span();
        }
        starts = open;
        !gone
    });
    for row in &mut t.rows {
        row.cells.retain(|c| !cell_gone(c));
        for cell in &mut row.cells {
            settle(&mut cell.blocks, depth + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gone(text: &str) -> Arc<Block> {
        let mut p = Paragraph::with_text(text, Default::default());
        p.mark.del = Some(1);
        p.runs.iter_mut().for_each(|r| r.props.del = Some(1));
        Arc::new(Block::Para(p))
    }

    fn kept(text: &str) -> Arc<Block> {
        Arc::new(Block::Para(Paragraph::with_text(text, Default::default())))
    }

    fn table(rows: usize, columns: usize) -> Table {
        let mut t = Table::new(rows, columns, 300.0);
        t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| c.blocks = vec![kept("x")]);
        t
    }

    #[test]
    fn a_deleted_paragraph_goes_and_the_last_one_stays() {
        let mut blocks = vec![kept("one"), gone("two"), kept("three"), gone("four")];
        settle(&mut blocks, 0);
        let texts: Vec<&str> = blocks.iter().filter_map(|b| b.as_para()).map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["one", "three", "four"]);
    }

    #[test]
    fn deleted_and_moved_rows_go() {
        let mut t = table(4, 2);
        t.rows[0].cells.iter_mut().for_each(|c| c.blocks = vec![gone("")]);
        t.rows[2].cells.iter_mut().for_each(|c| c.blocks = vec![gone("moved")]);
        settle_table(&mut t, 0);
        assert_eq!(t.rows.len(), 2);
    }

    #[test]
    fn a_table_with_no_rows_left_goes() {
        let mut t = table(1, 2);
        t.rows[0].cells.iter_mut().for_each(|c| c.blocks = vec![gone("x")]);
        let mut blocks = vec![Arc::new(Block::Table(t)), kept("after")];
        assert!(blocks_lose_any(&blocks, 0));
        settle(&mut blocks, 0);
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn a_deleted_column_goes() {
        let mut t = table(2, 3);
        t.rows.iter_mut().for_each(|r| r.cells[1].blocks = vec![gone("x")]);
        settle_table(&mut t, 0);
        assert!(t.rows.iter().all(|r| r.cells.len() == 2));
    }

    #[test]
    fn a_merged_cell_starts_in_the_row_left() {
        let mut t = table(3, 2);
        t.rows[0].cells.iter_mut().for_each(|c| c.blocks = vec![gone("x")]);
        t.rows[0].cells[0].props.vmerge = VMerge::Restart;
        t.rows[1].cells[0].props.vmerge = VMerge::Continue;
        t.rows[2].cells[0].props.vmerge = VMerge::Continue;
        settle_table(&mut t, 0);
        assert_eq!([t.rows[0].cells[0].props.vmerge, t.rows[1].cells[0].props.vmerge], [VMerge::Restart, VMerge::Continue]);
    }
}
