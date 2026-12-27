// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

// BlindCraft Launcher patch: table structure for the AT-SPI Table and
// TableCell interfaces. Adapted from the `accesskit_consumer/src/table.rs`
// helpers in the AccessKit issue #29 patch set
// (https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055).
// Upstream adds these as inherent methods of `NodeRef` in accesskit_consumer;
// here they are an extension trait, so accesskit_consumer is not vendored.

//! Table and grid structure.
//!
//! The schema follows ARIA: a table's `row_count` and `column_count` are its
//! logical size, which may be larger than the rows present in the tree (a
//! virtualised grid), and rows and cells carry their logical, zero-based
//! `row_index` and `column_index`. Header rows are counted in that index
//! space, as `aria-rowcount` counts them.
//!
//! Header-row convention: native table APIs (AT-SPI's Table interface among
//! them) expose column headers as header items of the table, not as data
//! rows. So the platform row count and row indices returned here leave out
//! the leading rows made only of `ColumnHeader` cells. A table with a header
//! row at `row_index` 0 and five data rows at `row_index` 1..=5 has
//! `row_count` 6 in AccessKit, `NRows` 5 on AT-SPI, and the data row with
//! `row_index` 3 is AT-SPI row 2, which Orca speaks as "row 3 of 5".

use accesskit::Role;
use accesskit_consumer::NodeRef;

/// Roles that expose a platform table or grid interface.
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

fn is_column_header_row(row: &NodeRef<'_>) -> bool {
    let mut cells = Vec::new();
    collect_cells(row, &mut cells);
    !cells.is_empty() && cells.iter().all(|c| c.role() == Role::ColumnHeader)
}

fn cell_column_index_in<'a>(cell: &NodeRef<'a>, cells: &[NodeRef<'a>]) -> usize {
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

/// Table queries on a node. See the module documentation for the row
/// numbering.
pub(crate) trait TableNode<'a>: Sized {
    /// Whether this node exposes a platform table or grid interface.
    fn is_table(&self) -> bool;
    /// Whether this node is an item of a table row (a cell or header cell)
    /// inside a table.
    fn is_table_cell(&self) -> bool;
    /// The nearest table or grid containing this node, looking through rows,
    /// row groups and generic containers only.
    fn table_ancestor(&self) -> Option<NodeRef<'a>>;
    /// The row containing this cell.
    fn table_row(&self) -> Option<NodeRef<'a>>;
    fn table_rows_split(&self) -> Rows<'a>;
    /// The table's data rows present in the tree, in tree order.
    fn table_rows(&self) -> Vec<NodeRef<'a>>;
    /// The number of data rows: the logical `row_count` less the header rows,
    /// or, when the table has no `row_count`, the data rows in the tree.
    fn table_row_count(&self) -> usize;
    /// The number of columns: the logical `column_count`, or the widest row
    /// in the tree.
    fn table_column_count(&self) -> usize;
    /// The platform index of this data row (zero-based, header rows left
    /// out), or `None` for a header row or a node that is not a table row.
    fn table_row_index(&self) -> Option<usize>;
    /// The cells of a row, in tree order.
    fn table_row_cells(&self) -> Vec<NodeRef<'a>>;
    /// The platform row index of this cell (header rows left out), or `None`
    /// for a cell in a header row.
    fn table_cell_row_index(&self) -> Option<usize>;
    /// The zero-based column index of this cell.
    fn table_cell_column_index(&self) -> Option<usize>;
    fn table_cell_row_span(&self) -> usize;
    fn table_cell_column_span(&self) -> usize;
    /// The cell covering the given platform row and column, if it is in the
    /// tree.
    fn table_cell_at(&self, row: usize, column: usize) -> Option<NodeRef<'a>>;
    /// The table's column header cells, one per column that has one in the
    /// tree (the last header row wins where header rows overlap), in column
    /// order.
    fn table_column_headers(&self) -> Vec<NodeRef<'a>>;
    /// The column header cells over the columns this cell spans.
    fn table_cell_column_headers(&self) -> Vec<NodeRef<'a>>;
    /// The row header cells of this cell's row.
    fn table_cell_row_headers(&self) -> Vec<NodeRef<'a>>;
}

impl<'a> TableNode<'a> for NodeRef<'a> {
    fn is_table(&self) -> bool {
        is_table_role(self.role())
    }

    fn is_table_cell(&self) -> bool {
        is_cell_role(self.role()) && self.table_row().is_some()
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
            if data.is_empty() && is_column_header_row(&row) {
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

    fn table_rows(&self) -> Vec<NodeRef<'a>> {
        self.table_rows_split().data
    }

    fn table_row_count(&self) -> usize {
        let rows = self.table_rows_split();
        match self.data().row_count() {
            Some(count) => count.saturating_sub(header_offset(&rows)),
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
                    .map(|c| cell_column_index_in(c, &cells) + c.table_cell_column_span())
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
        Some(match self.data().row_index() {
            Some(index) => index.saturating_sub(header_offset(&rows)),
            None => position,
        })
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
        if !rows.data.iter().any(|r| r.id() == row.id()) {
            return None;
        }
        match self.data().row_index() {
            Some(index) => Some(index.saturating_sub(header_offset(&rows))),
            None => row.table_row_index(),
        }
    }

    fn table_cell_column_index(&self) -> Option<usize> {
        let row = self.table_row()?;
        let cells = row.table_row_cells();
        Some(cell_column_index_in(self, &cells))
    }

    fn table_cell_row_span(&self) -> usize {
        self.data().row_span().unwrap_or(1).max(1)
    }

    fn table_cell_column_span(&self) -> usize {
        self.data().column_span().unwrap_or(1).max(1)
    }

    fn table_cell_at(&self, row: usize, column: usize) -> Option<NodeRef<'a>> {
        let rows = self.table_rows_split();
        let offset = header_offset(&rows);
        for (position, r) in rows.data.iter().enumerate() {
            let row_index = r
                .data()
                .row_index()
                .map_or(position, |i| i.saturating_sub(offset));
            let cells = r.table_row_cells();
            for cell in &cells {
                let first_row = cell
                    .data()
                    .row_index()
                    .map_or(row_index, |i| i.saturating_sub(offset));
                let first_column = cell_column_index_in(cell, &cells);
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
                let column = cell_column_index_in(cell, &cells);
                headers.retain(|(c, _)| *c != column);
                headers.push((column, *cell));
            }
        }
        // Column headers inside data rows (a table with no header row).
        for row in &rows.data {
            let cells = row.table_row_cells();
            for cell in cells.iter().filter(|c| c.role() == Role::ColumnHeader) {
                let column = cell_column_index_in(cell, &cells);
                if !headers.iter().any(|(c, _)| *c == column) {
                    headers.push((column, *cell));
                }
            }
        }
        headers.sort_by_key(|(c, _)| *c);
        headers.into_iter().map(|(_, cell)| cell).collect()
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
                h.table_cell_column_index()
                    .is_some_and(|c| (c..c + h.table_cell_column_span()).any(|c| span.contains(&c)))
            })
            .collect()
    }

    fn table_cell_row_headers(&self) -> Vec<NodeRef<'a>> {
        if self.role() == Role::RowHeader {
            return Vec::new();
        }
        match self.table_row() {
            Some(row) => row
                .table_row_cells()
                .into_iter()
                .filter(|c| c.role() == Role::RowHeader)
                .collect(),
            None => Vec::new(),
        }
    }
}

/// How many logical indices the header rows take before the data rows.
fn header_offset(rows: &Rows<'_>) -> usize {
    if rows.logical { rows.header.len() } else { 0 }
}
