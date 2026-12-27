// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

// BlindCraft patch (see vendor/README.md): the table structure that UI
// Automation's Grid, Table, GridItem and TableItem patterns read. Ported from
// `accesskit_consumer/src/table.rs` in the AccessKit #29 patch set
// (https://github.com/AccessKit/accesskit/issues/29,
// https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055),
// which targets AccessKit `main`. Inherent methods on `NodeRef` can't be added
// from outside `accesskit_consumer`, so they live here as the `TableNode`
// extension trait. Remove once upstream AccessKit ships table patterns.

//! Table and grid structure for the UIA table patterns.
//!
//! The schema follows ARIA: a table's `row_count` and `column_count` are its
//! logical size, which may be larger than the rows present in the tree (a
//! virtualised grid), and rows and cells carry their logical, zero-based
//! `row_index` and `column_index`. Header rows are counted in that index
//! space, as `aria-rowcount` counts them.
//!
//! UI Automation's Grid and Table patterns expose column headers as header
//! items of the table (`ITableProvider::GetColumnHeaders`), not as grid rows.
//! So the grid's row count and row indices here leave out the leading rows
//! made only of `ColumnHeader` cells: a table with a header row at
//! `row_index` 0 and data rows at `row_index` 1..=N has `row_count` N + 1,
//! Grid.RowCount N, and its data row with `row_index` 1 is GridItem.Row 0,
//! which screen readers speak as "row 1" (some add the header row back and
//! say "row 2"; that's the reader's choice).

use accesskit::Role;
use accesskit_consumer::NodeRef;

/// Roles that expose the Grid and Table patterns.
pub(crate) fn is_table_role(role: Role) -> bool {
    matches!(
        role,
        Role::Table | Role::Grid | Role::TreeGrid | Role::ListGrid
    )
}

/// Roles of the items of a table or grid row.
pub(crate) fn is_cell_role(role: Role) -> bool {
    matches!(
        role,
        Role::Cell | Role::GridCell | Role::ColumnHeader | Role::RowHeader
    )
}

/// Wrappers between a table and its rows, or a row and its cells, that the
/// table structure looks through.
fn is_transparent_role(role: Role) -> bool {
    matches!(role, Role::RowGroup | Role::GenericContainer)
}

/// A table's row, or a tree grid's (TagCraft's change).
fn is_row_role(role: Role) -> bool {
    matches!(role, Role::Row | Role::TreeItem)
}

fn collect_rows<'a>(node: &NodeRef<'a>, rows: &mut Vec<NodeRef<'a>>) {
    for child in node.children() {
        if child.is_hidden() {
            continue;
        }
        let role = child.role();
        if role == Role::Row {
            rows.push(child);
        } else if role == Role::TreeItem {
            // a tree grid's rows are its tree items, each inside its parent row
            // (TagCraft's change)
            rows.push(child);
            collect_rows(&child, rows);
        } else if is_transparent_role(role) {
            collect_rows(&child, rows);
        }
    }
}

fn collect_cells<'a>(node: &NodeRef<'a>, cells: &mut Vec<NodeRef<'a>>) {
    for child in node.children() {
        if child.is_hidden() {
            continue;
        }
        let role = child.role();
        if is_cell_role(role) {
            cells.push(child);
        } else if is_transparent_role(role) {
            collect_cells(&child, cells);
        }
    }
}

/// The table's rows as present in the tree, split into leading column-header
/// rows and data rows.
pub(crate) struct Rows<'a> {
    header: Vec<NodeRef<'a>>,
    data: Vec<NodeRef<'a>>,
    /// Whether rows carry logical indices (explicit `row_index`, or a
    /// `row_count` on the table), in which case header rows occupy the first
    /// indices of that space.
    logical: bool,
}

fn column_index_in<'a>(cell: &NodeRef<'a>, cells: &[NodeRef<'a>]) -> usize {
    if let Some(index) = cell.data().column_index() {
        return index;
    }
    let mut index = 0;
    for other in cells {
        if other.id() == cell.id() {
            break;
        }
        index = other.data().column_index().unwrap_or(index) + other.table_cell_column_span();
    }
    index
}

/// Table queries on a consumer node.
pub(crate) trait TableNode<'a> {
    /// Whether this node exposes the Grid and Table patterns.
    fn is_table(&self) -> bool;
    /// Whether this node is an item of a table row (a cell or header cell)
    /// inside a table.
    fn is_table_cell(&self) -> bool;
    /// Whether this node is a row of a table.
    fn is_table_row(&self) -> bool;
    /// The nearest table containing this node, looking through rows, row
    /// groups and generic containers only.
    fn table_ancestor(&self) -> Option<NodeRef<'a>>;
    /// The row containing this cell.
    fn table_row(&self) -> Option<NodeRef<'a>>;
    fn table_rows_split(&self) -> Rows<'a>;
    fn is_column_header_row(&self) -> bool;
    #[cfg(test)]
    /// The table's data rows present in the tree, in tree order.
    fn table_rows(&self) -> Vec<NodeRef<'a>>;
    #[cfg(test)]
    /// The table's leading rows of column headers.
    fn table_header_rows(&self) -> Vec<NodeRef<'a>>;
    /// The number of data rows: the logical `row_count` less the header
    /// rows, or, when the table has no `row_count`, the data rows in the tree.
    fn table_row_count(&self) -> usize;
    /// The number of columns: the logical `column_count`, or the widest row
    /// in the tree.
    fn table_column_count(&self) -> usize;
    /// The grid index of this data row (zero-based, header rows left out),
    /// or `None` for a header row or a node that is not a table row.
    fn table_row_index(&self) -> Option<usize>;
    /// The cells of a row, in tree order.
    fn table_row_cells(&self) -> Vec<NodeRef<'a>>;
    /// The grid row index of this cell (header rows left out), or `None` for
    /// a cell in a header row.
    fn table_cell_row_index(&self) -> Option<usize>;
    /// The zero-based column index of this cell.
    fn table_cell_column_index(&self) -> Option<usize>;
    fn table_cell_row_span(&self) -> usize;
    fn table_cell_column_span(&self) -> usize;
    /// The cell covering the given grid row and column, if it is in the tree.
    fn table_cell_at(&self, row: usize, column: usize) -> Option<NodeRef<'a>>;
    /// The table's column header cells, one per column that has one in the
    /// tree (the last header row wins where header rows overlap), in column
    /// order.
    fn table_column_headers(&self) -> Vec<NodeRef<'a>>;
    /// The table's row header cells in the tree, in row order.
    fn table_row_headers(&self) -> Vec<NodeRef<'a>>;
    /// The column header cells whose columns overlap the columns this cell
    /// spans.
    fn table_cell_column_headers(&self) -> Vec<NodeRef<'a>>;
    /// The row header cells whose rows overlap the rows this cell spans.
    fn table_cell_row_headers(&self) -> Vec<NodeRef<'a>>;
    /// The selected cells in the tree, in tree order.
    fn table_selected_cells(&self) -> Vec<NodeRef<'a>>;
}

impl<'a> Rows<'a> {
    /// How many logical indices the header rows take before the data rows.
    fn header_offset(&self) -> usize {
        if self.logical { self.header.len() } else { 0 }
    }

    /// The grid row of data row `r` at tree position `position`.
    fn row_index_of(&self, position: usize, r: &NodeRef<'a>) -> usize {
        r.data()
            .row_index()
            .map_or(position, |i| i.saturating_sub(self.header_offset()))
    }

    /// The first grid row of `cell` in data row `r` at `position`.
    fn cell_first_row(&self, position: usize, r: &NodeRef<'a>, cell: &NodeRef<'a>) -> usize {
        cell.data().row_index().map_or_else(
            || self.row_index_of(position, r),
            |i| i.saturating_sub(self.header_offset()),
        )
    }
}

impl<'a> TableNode<'a> for NodeRef<'a> {
    fn is_table(&self) -> bool {
        is_table_role(self.role())
    }

    fn is_table_cell(&self) -> bool {
        is_cell_role(self.role()) && self.table_row().is_some()
    }

    fn is_table_row(&self) -> bool {
        is_row_role(self.role()) && self.table_ancestor().is_some()
    }

    fn table_ancestor(&self) -> Option<NodeRef<'a>> {
        let mut current = self.parent()?;
        loop {
            let role = current.role();
            if is_table_role(role) {
                return Some(current);
            }
            if !is_row_role(role) && !is_transparent_role(role) {
                return None;
            }
            current = current.parent()?;
        }
    }

    fn table_row(&self) -> Option<NodeRef<'a>> {
        let mut current = self.parent()?;
        loop {
            let role = current.role();
            if is_row_role(role) {
                return current.table_ancestor().map(|_| current);
            }
            if !is_transparent_role(role) {
                return None;
            }
            current = current.parent()?;
        }
    }

    fn table_rows_split(&self) -> Rows<'a> {
        let mut all = Vec::new();
        collect_rows(self, &mut all);
        let logical =
            self.data().row_count().is_some() || all.iter().any(|r| r.data().row_index().is_some());
        let mut header = Vec::new();
        let mut data = Vec::new();
        for row in all {
            // A row made only of column headers, before any data row.
            if data.is_empty() && row.is_column_header_row() {
                header.push(row);
            } else {
                data.push(row);
            }
        }
        Rows {
            header,
            data,
            logical,
        }
    }

    fn is_column_header_row(&self) -> bool {
        let mut cells = Vec::new();
        collect_cells(self, &mut cells);
        !cells.is_empty() && cells.iter().all(|c| c.role() == Role::ColumnHeader)
    }

    #[cfg(test)]
    fn table_rows(&self) -> Vec<NodeRef<'a>> {
        self.table_rows_split().data
    }

    #[cfg(test)]
    fn table_header_rows(&self) -> Vec<NodeRef<'a>> {
        self.table_rows_split().header
    }

    fn table_row_count(&self) -> usize {
        let rows = self.table_rows_split();
        match self.data().row_count() {
            Some(count) => count.saturating_sub(rows.header_offset()),
            None => match rows.data.iter().filter_map(|r| r.data().row_index()).max() {
                Some(max) => (max + 1)
                    .saturating_sub(rows.header.len())
                    .max(rows.data.len()),
                None => rows.data.len(),
            },
        }
    }

    fn table_column_count(&self) -> usize {
        if let Some(count) = self.data().column_count() {
            return count;
        }
        let rows = self.table_rows_split();
        rows.header
            .iter()
            .chain(rows.data.iter())
            .map(|row| {
                let cells = row.table_row_cells();
                cells
                    .iter()
                    .map(|c| column_index_in(c, &cells) + c.table_cell_column_span())
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    }

    fn table_row_index(&self) -> Option<usize> {
        let table = self.table_ancestor()?;
        let rows = table.table_rows_split();
        let position = rows.data.iter().position(|r| r.id() == self.id())?;
        Some(rows.row_index_of(position, self))
    }

    fn table_row_cells(&self) -> Vec<NodeRef<'a>> {
        let mut cells = Vec::new();
        collect_cells(self, &mut cells);
        cells
    }

    fn table_cell_row_index(&self) -> Option<usize> {
        let row = self.table_row()?;
        let table = row.table_ancestor()?;
        let rows = table.table_rows_split();
        let position = rows.data.iter().position(|r| r.id() == row.id())?;
        Some(rows.cell_first_row(position, &row, self))
    }

    fn table_cell_column_index(&self) -> Option<usize> {
        let row = self.table_row()?;
        let cells = row.table_row_cells();
        Some(column_index_in(self, &cells))
    }

    fn table_cell_row_span(&self) -> usize {
        self.data().row_span().unwrap_or(1).max(1)
    }

    fn table_cell_column_span(&self) -> usize {
        self.data().column_span().unwrap_or(1).max(1)
    }

    fn table_cell_at(&self, row: usize, column: usize) -> Option<NodeRef<'a>> {
        let rows = self.table_rows_split();
        for (position, r) in rows.data.iter().enumerate() {
            let cells = r.table_row_cells();
            for cell in &cells {
                let first_row = rows.cell_first_row(position, r, cell);
                let first_column = column_index_in(cell, &cells);
                if (first_row..first_row + cell.table_cell_row_span()).contains(&row)
                    && (first_column..first_column + cell.table_cell_column_span())
                        .contains(&column)
                {
                    return Some(*cell);
                }
            }
        }
        None
    }

    fn table_column_headers(&self) -> Vec<NodeRef<'a>> {
        let rows = self.table_rows_split();
        let mut headers: Vec<(usize, NodeRef<'a>)> = Vec::new();
        for row in &rows.header {
            let cells = row.table_row_cells();
            for cell in &cells {
                let column = column_index_in(cell, &cells);
                headers.retain(|(c, _)| *c != column);
                headers.push((column, *cell));
            }
        }
        // Column headers inside data rows (a table with no header row).
        for row in &rows.data {
            let cells = row.table_row_cells();
            for cell in cells.iter().filter(|c| c.role() == Role::ColumnHeader) {
                let column = column_index_in(cell, &cells);
                if !headers.iter().any(|(c, _)| *c == column) {
                    headers.push((column, *cell));
                }
            }
        }
        headers.sort_by_key(|(c, _)| *c);
        headers.into_iter().map(|(_, cell)| cell).collect()
    }

    fn table_row_headers(&self) -> Vec<NodeRef<'a>> {
        self.table_rows_split()
            .data
            .iter()
            .flat_map(|row| row.table_row_cells())
            .filter(|cell| cell.role() == Role::RowHeader)
            .collect()
    }

    fn table_cell_column_headers(&self) -> Vec<NodeRef<'a>> {
        if self.role() == Role::ColumnHeader {
            return Vec::new();
        }
        let (Some(table), Some(column)) = (self.table_ancestor(), self.table_cell_column_index())
        else {
            return Vec::new();
        };
        let span = column..column + self.table_cell_column_span();
        table
            .table_column_headers()
            .into_iter()
            .filter(|h| {
                h.table_cell_column_index().is_some_and(|c| {
                    let end = c + h.table_cell_column_span();
                    c < span.end && span.start < end
                })
            })
            .collect()
    }

    fn table_cell_row_headers(&self) -> Vec<NodeRef<'a>> {
        if self.role() == Role::RowHeader {
            return Vec::new();
        }
        let (Some(table), Some(row)) = (self.table_ancestor(), self.table_cell_row_index()) else {
            return Vec::new();
        };
        let span = row..row + self.table_cell_row_span();
        let rows = table.table_rows_split();
        let mut headers = Vec::new();
        for (position, r) in rows.data.iter().enumerate() {
            for cell in r.table_row_cells() {
                if cell.role() != Role::RowHeader {
                    continue;
                }
                let first = rows.cell_first_row(position, r, &cell);
                let end = first + cell.table_cell_row_span();
                if first < span.end && span.start < end {
                    headers.push(cell);
                }
            }
        }
        headers
    }

    fn table_selected_cells(&self) -> Vec<NodeRef<'a>> {
        let rows = self.table_rows_split();
        rows.header
            .iter()
            .chain(rows.data.iter())
            .flat_map(|row| row.table_row_cells())
            .filter(|cell| cell.is_selected() == Some(true))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
    use accesskit_consumer::{NodeRef, Tree, TreeState};

    use super::TableNode;

    const ROOT: NodeId = NodeId(0);
    const TABLE: NodeId = NodeId(1);
    const HEADER_ROW: NodeId = NodeId(2);
    const HEADER_NAME: NodeId = NodeId(3);
    const HEADER_VERSION: NodeId = NodeId(4);
    const HEADER_SIZE: NodeId = NodeId(5);
    const ROW_1: NodeId = NodeId(6);
    const ROW_1_NAME: NodeId = NodeId(7);
    const ROW_1_VERSION: NodeId = NodeId(8);
    const ROW_1_SIZE: NodeId = NodeId(9);
    const ROW_2: NodeId = NodeId(10);
    const ROW_2_NAME: NodeId = NodeId(11);
    const ROW_2_WIDE: NodeId = NodeId(12);

    /// The launcher's convention: a header row at `row_index` 0, data rows
    /// at 1 and 2, `row_count` 3, three columns. The first column holds row
    /// headers; row 2's second cell spans the last two columns.
    fn launcher_table() -> Tree {
        let mut table = Node::new(Role::Table);
        table.set_label("Versions");
        table.set_row_count(3);
        table.set_column_count(3);
        table.set_children(vec![HEADER_ROW, ROW_1, ROW_2]);
        let row = |index: usize, cells: Vec<NodeId>| {
            let mut n = Node::new(Role::Row);
            n.set_row_index(index);
            n.set_children(cells);
            n
        };
        let cell = |role: Role, label: &str, column: usize| {
            let mut n = Node::new(role);
            n.set_label(label);
            n.set_column_index(column);
            n
        };
        let mut wide = cell(Role::Cell, "Both", 1);
        wide.set_column_span(2);
        let mut root = Node::new(Role::Window);
        root.set_children(vec![TABLE]);
        let update = TreeUpdate {
            nodes: vec![
                (ROOT, root),
                (TABLE, table),
                (
                    HEADER_ROW,
                    row(0, vec![HEADER_NAME, HEADER_VERSION, HEADER_SIZE]),
                ),
                (HEADER_NAME, cell(Role::ColumnHeader, "Name", 0)),
                (HEADER_VERSION, cell(Role::ColumnHeader, "Version", 1)),
                (HEADER_SIZE, cell(Role::ColumnHeader, "Size", 2)),
                (ROW_1, row(1, vec![ROW_1_NAME, ROW_1_VERSION, ROW_1_SIZE])),
                (ROW_1_NAME, cell(Role::RowHeader, "Fabric", 0)),
                (ROW_1_VERSION, cell(Role::Cell, "1.21", 1)),
                (ROW_1_SIZE, cell(Role::Cell, "40 MB", 2)),
                (ROW_2, row(2, vec![ROW_2_NAME, ROW_2_WIDE])),
                (ROW_2_NAME, cell(Role::RowHeader, "Forge", 0)),
                (ROW_2_WIDE, wide),
            ],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        };
        Tree::new(update, true)
    }

    fn node<'a>(state: &'a TreeState, id: NodeId) -> NodeRef<'a> {
        state.node_by_tree_local_id(id, TreeId::ROOT).unwrap()
    }

    fn labels(nodes: &[NodeRef]) -> Vec<String> {
        nodes.iter().map(|n| n.label().unwrap_or_default()).collect()
    }

    /// A tree grid (TagCraft's Checker): its rows are tree items, one inside
    /// the other, after a header row.
    #[test]
    fn a_tree_grids_rows_are_its_tree_items() {
        let new = |role: Role, label: &str, row: usize, column: Option<usize>, kids: &[u64]| {
            let mut n = Node::new(role);
            n.set_label(label);
            n.set_row_index(row);
            if let Some(column) = column {
                n.set_column_index(column);
            }
            n.set_children(kids.iter().map(|k| NodeId(*k)).collect::<Vec<_>>());
            n
        };
        let mut root = Node::new(Role::Window);
        root.set_children(vec![NodeId(1)]);
        let mut grid = Node::new(Role::TreeGrid);
        grid.set_row_count(3);
        grid.set_column_count(2);
        grid.set_children(vec![NodeId(2), NodeId(5)]);
        let update = TreeUpdate {
            nodes: vec![
                (ROOT, root),
                (NodeId(1), grid),
                (NodeId(2), new(Role::Row, "", 0, None, &[3, 4])),
                (NodeId(3), new(Role::ColumnHeader, "Issue", 0, Some(0), &[])),
                (NodeId(4), new(Role::ColumnHeader, "Count", 0, Some(1), &[])),
                (NodeId(5), new(Role::TreeItem, "PDF/UA", 1, None, &[6, 7, 8])),
                (NodeId(6), new(Role::Cell, "PDF/UA", 1, Some(0), &[])),
                (NodeId(7), new(Role::Cell, "2 errors", 1, Some(1), &[])),
                (NodeId(8), new(Role::TreeItem, "Title", 2, None, &[9, 10])),
                (NodeId(9), new(Role::Cell, "Title", 2, Some(0), &[])),
                (NodeId(10), new(Role::Cell, "1 error", 2, Some(1), &[])),
            ],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        };
        let tree = Tree::new(update, true);
        let state = tree.state();
        let grid = node(state, NodeId(1));
        assert_eq!((grid.table_row_count(), grid.table_rows().len()), (2, 2));
        let cell = node(state, NodeId(10));
        assert!(cell.is_table_cell());
        assert_eq!(cell.table_cell_row_index(), Some(1));
        assert_eq!(labels(&cell.table_cell_column_headers()), ["Count"]);
        assert_eq!(grid.table_cell_at(1, 1).map(|c| c.id()), Some(cell.id()));
        // a row's cells are its own, not those of the rows inside it
        assert_eq!(labels(&node(state, NodeId(5)).table_row_cells()), ["PDF/UA", "2 errors"]);
    }

    #[test]
    fn counts_leave_out_the_header_row() {
        let tree = launcher_table();
        let state = tree.state();
        let table = node(state, TABLE);
        assert!(table.is_table());
        assert_eq!(table.table_row_count(), 2);
        assert_eq!(table.table_column_count(), 3);
        assert_eq!(table.table_rows().len(), 2);
        assert_eq!(table.table_header_rows().len(), 1);
        assert_eq!(node(state, HEADER_ROW).table_row_index(), None);
        assert_eq!(node(state, ROW_1).table_row_index(), Some(0));
        assert_eq!(node(state, ROW_2).table_row_index(), Some(1));
    }

    #[test]
    fn cell_positions_and_lookup() {
        let tree = launcher_table();
        let state = tree.state();
        let table = node(state, TABLE);
        let version = node(state, ROW_1_VERSION);
        assert!(version.is_table_cell());
        assert_eq!(version.table_cell_row_index(), Some(0));
        assert_eq!(version.table_cell_column_index(), Some(1));
        let header = node(state, HEADER_VERSION);
        assert!(header.is_table_cell());
        assert_eq!(header.table_cell_row_index(), None);
        assert_eq!(header.table_cell_column_index(), Some(1));
        assert_eq!(table.table_cell_at(0, 1).unwrap().id(), version.id());
        assert_eq!(
            table.table_cell_at(1, 2).unwrap().id(),
            node(state, ROW_2_WIDE).id()
        );
        assert!(table.table_cell_at(2, 0).is_none());
    }

    #[test]
    fn header_association() {
        let tree = launcher_table();
        let state = tree.state();
        let table = node(state, TABLE);
        assert_eq!(
            labels(&table.table_column_headers()),
            ["Name", "Version", "Size"]
        );
        assert_eq!(labels(&table.table_row_headers()), ["Fabric", "Forge"]);
        let version = node(state, ROW_1_VERSION);
        assert_eq!(labels(&version.table_cell_column_headers()), ["Version"]);
        assert_eq!(labels(&version.table_cell_row_headers()), ["Fabric"]);
        let wide = node(state, ROW_2_WIDE);
        assert_eq!(
            labels(&wide.table_cell_column_headers()),
            ["Version", "Size"]
        );
        assert_eq!(labels(&wide.table_cell_row_headers()), ["Forge"]);
        assert!(
            node(state, HEADER_NAME)
                .table_cell_column_headers()
                .is_empty()
        );
        assert!(node(state, ROW_1_NAME).table_cell_row_headers().is_empty());
    }
}
