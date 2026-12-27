// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

// BlindCraft Launcher patch: AT-SPI Table and TableCell, adapted from the
// AccessKit issue #29 patch set
// (https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055).

//! The AT-SPI `org.a11y.atspi.Table` and `org.a11y.atspi.TableCell`
//! interfaces, on top of the table structure in `table_tree`.
//!
//! Rows and columns are the platform's: zero-based, with the leading rows of
//! column headers left out (they are reached through `GetColumnHeader`). In a
//! table whose header row has `row_index` 0 and whose `row_count` is 6,
//! `NRows` is 5 and the data row with AccessKit `row_index` 3 is row 2.
//!
//! AT-SPI carries rows, columns and child indices as `int32`. Counts beyond
//! `i32::MAX` are clamped to `i32::MAX`. A child index is
//! `row * NColumns + column`; where that product does not fit in an `int32`
//! `GetIndexAt` returns -1. Cells that are not in the tree (scrolled out of a
//! virtualised grid) are reported as the null object, with zero extents.

use accesskit::Role;
use accesskit_consumer::NodeRef;

use crate::{
    Error, FullNodeId, PlatformNode, Result,
    node::NodeWrapper,
    table_tree::{TableNode, is_cell_role},
};

/// A non-negative AT-SPI `int32` argument as an index.
fn index(value: i32) -> Option<usize> {
    usize::try_from(value).ok()
}

/// A count or index as an AT-SPI `int32`, clamped to `i32::MAX`.
fn clamp(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The data rows of a table in the tree, with their platform row indices.
fn indexed_rows<'a>(table: &NodeRef<'a>) -> Vec<(usize, NodeRef<'a>)> {
    table
        .table_rows()
        .into_iter()
        .filter_map(|row| row.table_row_index().map(|index| (index, row)))
        .collect()
}

fn row_at<'a>(table: &NodeRef<'a>, row: usize) -> Option<NodeRef<'a>> {
    indexed_rows(table)
        .into_iter()
        .find(|(index, _)| *index == row)
        .map(|(_, node)| node)
}

fn column_header_at<'a>(table: &NodeRef<'a>, column: usize) -> Option<NodeRef<'a>> {
    table.table_column_headers().into_iter().find(|header| {
        header
            .table_cell_column_index()
            .is_some_and(|first| (first..first + header.table_cell_column_span()).contains(&column))
    })
}

fn row_header_of<'a>(row: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    row.table_row_cells()
        .into_iter()
        .find(|cell| cell.role() == Role::RowHeader)
}

fn caption_of<'a>(table: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    fn find<'a>(node: &NodeRef<'a>) -> Option<NodeRef<'a>> {
        for child in node.children() {
            if child.is_hidden() {
                continue;
            }
            match child.role() {
                Role::Caption => return Some(child),
                Role::RowGroup | Role::GenericContainer => {
                    if let Some(caption) = find(&child) {
                        return Some(caption);
                    }
                }
                _ => {}
            }
        }
        None
    }
    find(table)
}

/// Whether a cell takes part in row and column selection: data cells only,
/// not row or column headers.
fn is_data_cell(cell: &NodeRef<'_>) -> bool {
    matches!(cell.role(), Role::Cell | Role::GridCell)
}

fn is_selected_data_cell(cell: &NodeRef<'_>) -> bool {
    is_data_cell(cell) && cell.is_selected() == Some(true)
}

/// Whether a data row is selected: the row itself is, or else every data
/// cell of it is. A table with no selection state answers false.
fn is_row_selected(row: &NodeRef<'_>) -> bool {
    if let Some(selected) = row.is_selected() {
        return selected;
    }
    let cells: Vec<_> = row
        .table_row_cells()
        .into_iter()
        .filter(is_data_cell)
        .collect();
    !cells.is_empty() && cells.iter().all(is_selected_data_cell)
}

/// The columns in which every data cell is selected. AccessKit has no
/// column selection state, so this is only known when every data row is in
/// the tree; in a virtualised grid no column is reported as selected.
fn selected_columns(table: &NodeRef<'_>) -> Vec<i32> {
    let rows = table.table_rows();
    if rows.is_empty() || rows.len() < table.table_row_count() {
        return Vec::new();
    }
    let mut columns = Vec::new();
    for column in 0..table.table_column_count() {
        let mut any = false;
        let all = rows.iter().all(|row| {
            row.table_row_cells()
                .iter()
                .filter(|cell| is_data_cell(cell))
                .filter(|cell| {
                    cell.table_cell_column_index().is_some_and(|first| {
                        (first..first + cell.table_cell_column_span()).contains(&column)
                    })
                })
                .all(|cell| {
                    any = true;
                    is_selected_data_cell(cell)
                })
        });
        if any && all {
            columns.push(clamp(column));
        }
    }
    columns
}

fn is_column_selected(table: &NodeRef<'_>, column: usize) -> bool {
    i32::try_from(column).is_ok_and(|column| selected_columns(table).contains(&column))
}

fn selected_rows(table: &NodeRef<'_>) -> Vec<i32> {
    let mut rows: Vec<i32> = indexed_rows(table)
        .into_iter()
        .filter(|(_, row)| is_row_selected(row))
        .map(|(index, _)| clamp(index))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// The child index of a cell, or -1 when it does not fit in an `int32`.
fn index_at(columns: usize, row: usize, column: usize) -> i32 {
    row.checked_mul(columns)
        .and_then(|i| i.checked_add(column))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1)
}

/// Whether a node gets `org.a11y.atspi.Table`.
pub(crate) fn supports_table(node: &NodeRef<'_>) -> bool {
    node.is_table()
}

/// Whether a node gets `org.a11y.atspi.TableCell`.
pub(crate) fn supports_table_cell(node: &NodeRef<'_>) -> bool {
    is_cell_role(node.role()) && node.is_table_cell()
}

/// The extents of the cell at a child index, as returned by
/// `GetRowColumnExtentsAtIndex`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellExtents {
    pub found: bool,
    pub row: i32,
    pub column: i32,
    pub row_span: i32,
    pub column_span: i32,
    pub is_selected: bool,
}

impl PlatformNode {
    fn resolve_for_table<F, T>(&self, f: F) -> Result<T>
    where
        for<'a> F: FnOnce(NodeRef<'a>) -> Result<T>,
    {
        self.resolve_node(|node| {
            if supports_table(&node) {
                f(node)
            } else {
                Err(Error::UnsupportedInterface)
            }
        })
    }

    fn resolve_for_table_cell<F, T>(&self, f: F) -> Result<T>
    where
        for<'a> F: FnOnce(NodeRef<'a>) -> Result<T>,
    {
        self.resolve_node(|node| {
            if supports_table_cell(&node) {
                f(node)
            } else {
                Err(Error::UnsupportedInterface)
            }
        })
    }

    pub fn supports_table(&self) -> Result<bool> {
        self.resolve_node(|node| Ok(supports_table(&node)))
    }

    pub fn supports_table_cell(&self) -> Result<bool> {
        self.resolve_node(|node| Ok(supports_table_cell(&node)))
    }

    // org.a11y.atspi.Table

    pub fn table_n_rows(&self) -> Result<i32> {
        self.resolve_for_table(|table| Ok(clamp(table.table_row_count())))
    }

    pub fn table_n_columns(&self) -> Result<i32> {
        self.resolve_for_table(|table| Ok(clamp(table.table_column_count())))
    }

    /// A `Caption` child of the table, if it has one; otherwise `None` (the
    /// null object).
    pub fn table_caption(&self) -> Result<Option<FullNodeId>> {
        self.resolve_for_table(|table| Ok(caption_of(&table).map(|caption| caption.id())))
    }

    /// AccessKit has no table summary object, so this is always `None`.
    pub fn table_summary(&self) -> Result<Option<FullNodeId>> {
        self.resolve_for_table(|_| Ok(None))
    }

    pub fn table_n_selected_rows(&self) -> Result<i32> {
        self.resolve_for_table(|table| Ok(clamp(selected_rows(&table).len())))
    }

    pub fn table_n_selected_columns(&self) -> Result<i32> {
        self.resolve_for_table(|table| Ok(clamp(selected_columns(&table).len())))
    }

    /// The cell at a row and column, or `None` when that cell is not in the
    /// tree or the position is out of range.
    pub fn table_accessible_at(&self, row: i32, column: i32) -> Result<Option<FullNodeId>> {
        self.resolve_for_table(|table| {
            let (Some(row), Some(column)) = (index(row), index(column)) else {
                return Ok(None);
            };
            Ok(table.table_cell_at(row, column).map(|cell| cell.id()))
        })
    }

    /// `row * NColumns + column`, or -1 when out of range or when the index
    /// does not fit in an `int32`.
    pub fn table_index_at(&self, row: i32, column: i32) -> Result<i32> {
        self.resolve_for_table(|table| {
            let (Some(row), Some(column)) = (index(row), index(column)) else {
                return Ok(-1);
            };
            let columns = table.table_column_count();
            if column >= columns || row >= table.table_row_count() {
                return Ok(-1);
            }
            Ok(index_at(columns, row, column))
        })
    }

    pub fn table_row_at_index(&self, index: i32) -> Result<i32> {
        self.resolve_for_table(|table| {
            let columns = table.table_column_count();
            match self::index(index) {
                Some(index) if columns > 0 => Ok(clamp(index / columns)),
                _ => Ok(-1),
            }
        })
    }

    pub fn table_column_at_index(&self, index: i32) -> Result<i32> {
        self.resolve_for_table(|table| {
            let columns = table.table_column_count();
            match self::index(index) {
                Some(index) if columns > 0 => Ok(clamp(index % columns)),
                _ => Ok(-1),
            }
        })
    }

    /// The name of the row's row header, if it has one in the tree.
    pub fn table_row_description(&self, row: i32) -> Result<String> {
        self.resolve_for_table(|table| {
            Ok(index(row)
                .and_then(|row| row_at(&table, row))
                .and_then(|row| row_header_of(&row))
                .and_then(|header| NodeWrapper(&header).name())
                .unwrap_or_default())
        })
    }

    /// The name of the column's column header, if it has one in the tree.
    pub fn table_column_description(&self, column: i32) -> Result<String> {
        self.resolve_for_table(|table| {
            Ok(index(column)
                .and_then(|column| column_header_at(&table, column))
                .and_then(|header| NodeWrapper(&header).name())
                .unwrap_or_default())
        })
    }

    /// The number of rows spanned by the cell at a position, or 0 when that
    /// cell is not in the tree.
    pub fn table_row_extent_at(&self, row: i32, column: i32) -> Result<i32> {
        self.resolve_for_table(|table| {
            let (Some(row), Some(column)) = (index(row), index(column)) else {
                return Ok(0);
            };
            Ok(table
                .table_cell_at(row, column)
                .map_or(0, |cell| clamp(cell.table_cell_row_span())))
        })
    }

    /// The number of columns spanned by the cell at a position, or 0 when
    /// that cell is not in the tree.
    pub fn table_column_extent_at(&self, row: i32, column: i32) -> Result<i32> {
        self.resolve_for_table(|table| {
            let (Some(row), Some(column)) = (index(row), index(column)) else {
                return Ok(0);
            };
            Ok(table
                .table_cell_at(row, column)
                .map_or(0, |cell| clamp(cell.table_cell_column_span())))
        })
    }

    pub fn table_row_header(&self, row: i32) -> Result<Option<FullNodeId>> {
        self.resolve_for_table(|table| {
            Ok(index(row)
                .and_then(|row| row_at(&table, row))
                .and_then(|row| row_header_of(&row))
                .map(|header| header.id()))
        })
    }

    pub fn table_column_header(&self, column: i32) -> Result<Option<FullNodeId>> {
        self.resolve_for_table(|table| {
            Ok(index(column)
                .and_then(|column| column_header_at(&table, column))
                .map(|header| header.id()))
        })
    }

    /// The selected data rows in the tree, in row order.
    pub fn table_selected_rows(&self) -> Result<Vec<i32>> {
        self.resolve_for_table(|table| Ok(selected_rows(&table)))
    }

    /// The columns whose data cells are all selected, in column order.
    pub fn table_selected_columns(&self) -> Result<Vec<i32>> {
        self.resolve_for_table(|table| Ok(selected_columns(&table)))
    }

    pub fn table_is_row_selected(&self, row: i32) -> Result<bool> {
        self.resolve_for_table(|table| {
            Ok(index(row)
                .and_then(|row| row_at(&table, row))
                .is_some_and(|row| is_row_selected(&row)))
        })
    }

    pub fn table_is_column_selected(&self, column: i32) -> Result<bool> {
        self.resolve_for_table(|table| {
            Ok(index(column).is_some_and(|column| is_column_selected(&table, column)))
        })
    }

    pub fn table_is_selected(&self, row: i32, column: i32) -> Result<bool> {
        self.resolve_for_table(|table| {
            let (Some(row), Some(column)) = (index(row), index(column)) else {
                return Ok(false);
            };
            Ok(table
                .table_cell_at(row, column)
                .is_some_and(|cell| is_selected_data_cell(&cell)))
        })
    }

    /// Row and column selection is left to the application, so the
    /// `Add*Selection` and `Remove*Selection` methods report failure.
    pub fn table_change_selection(&self) -> Result<bool> {
        self.resolve_for_table(|_| Ok(false))
    }

    pub fn table_row_column_extents_at_index(&self, index: i32) -> Result<CellExtents> {
        self.resolve_for_table(|table| {
            let columns = table.table_column_count();
            let Some(index) = self::index(index).filter(|_| columns > 0) else {
                return Ok(CellExtents::default());
            };
            let (row, column) = (index / columns, index % columns);
            Ok(match table.table_cell_at(row, column) {
                Some(cell) => CellExtents {
                    found: true,
                    row: clamp(row),
                    column: clamp(column),
                    row_span: clamp(cell.table_cell_row_span()),
                    column_span: clamp(cell.table_cell_column_span()),
                    is_selected: is_selected_data_cell(&cell),
                },
                None => CellExtents::default(),
            })
        })
    }

    // org.a11y.atspi.TableCell

    /// The cell's (row, column). Cells in the leading column-header rows are
    /// not in a data row, so their row is -1.
    pub fn table_cell_position(&self) -> Result<(i32, i32)> {
        self.resolve_for_table_cell(|cell| {
            Ok((
                cell.table_cell_row_index().map_or(-1, clamp),
                cell.table_cell_column_index().map_or(-1, clamp),
            ))
        })
    }

    pub fn table_cell_row_span(&self) -> Result<i32> {
        self.resolve_for_table_cell(|cell| Ok(clamp(cell.table_cell_row_span())))
    }

    pub fn table_cell_column_span(&self) -> Result<i32> {
        self.resolve_for_table_cell(|cell| Ok(clamp(cell.table_cell_column_span())))
    }

    pub fn table_cell_table(&self) -> Result<Option<FullNodeId>> {
        self.resolve_for_table_cell(|cell| Ok(cell.table_ancestor().map(|table| table.id())))
    }

    /// `GetRowColumnSpan`: (row, column, row span, column span), with the
    /// row as in [`Self::table_cell_position`].
    pub fn table_cell_row_column_span(&self) -> Result<(i32, i32, i32, i32)> {
        self.resolve_for_table_cell(|cell| {
            Ok((
                cell.table_cell_row_index().map_or(-1, clamp),
                cell.table_cell_column_index().map_or(-1, clamp),
                clamp(cell.table_cell_row_span()),
                clamp(cell.table_cell_column_span()),
            ))
        })
    }

    pub fn table_cell_row_header_cells(&self) -> Result<Vec<FullNodeId>> {
        self.resolve_for_table_cell(|cell| {
            Ok(cell
                .table_cell_row_headers()
                .into_iter()
                .map(|header| header.id())
                .collect())
        })
    }

    pub fn table_cell_column_header_cells(&self) -> Result<Vec<FullNodeId>> {
        self.resolve_for_table_cell(|cell| {
            Ok(cell
                .table_cell_column_headers()
                .into_iter()
                .map(|header| header.id())
                .collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Adapter, AdapterCallback, AppContext, Event, InterfaceSet, WindowBounds};
    use accesskit::{
        ActionHandler, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate,
    };
    use accesskit_consumer::FullNodeId;
    use atspi_common::Interface;

    struct NoOpCallback;

    impl AdapterCallback for NoOpCallback {
        fn register_interfaces(&self, _: &Adapter, _: FullNodeId, _: InterfaceSet) {}
        fn unregister_interfaces(&self, _: &Adapter, _: FullNodeId, _: InterfaceSet) {}
        fn emit_event(&self, _: &Adapter, _: Event) {}
    }

    struct NoOpActionHandler;

    impl ActionHandler for NoOpActionHandler {
        fn do_action(&mut self, _: ActionRequest) {}
    }

    fn adapter(update: TreeUpdate) -> Adapter {
        Adapter::new(
            &AppContext::new(None),
            NoOpCallback,
            update,
            true,
            WindowBounds::default(),
            NoOpActionHandler,
        )
    }

    fn id(adapter: &Adapter, node: NodeId) -> FullNodeId {
        adapter.full_node_id(node).unwrap()
    }

    // The shape BlindCraft Launcher builds: a table of 3 columns with a
    // header row at row_index 0 and 3 data rows at row_index 1..=3.
    const ROOT: NodeId = NodeId(0);
    const TABLE: NodeId = NodeId(1);
    const HEADER_ROW: NodeId = NodeId(10);
    const ROW_BASE: u64 = 20;
    const COLUMNS: [&str; 3] = ["Name", "Version", "Loader"];

    fn header_id(column: usize) -> NodeId {
        NodeId(11 + column as u64)
    }

    fn row_id(data_row: usize) -> NodeId {
        NodeId(ROW_BASE + 10 * data_row as u64)
    }

    fn cell_id(data_row: usize, column: usize) -> NodeId {
        NodeId(ROW_BASE + 10 * data_row as u64 + 1 + column as u64)
    }

    fn launcher_table() -> TreeUpdate {
        let mut nodes = Vec::new();
        let mut root = Node::new(Role::Window);
        root.set_children(vec![TABLE]);
        nodes.push((ROOT, root));
        let mut table = Node::new(Role::Table);
        table.set_label("Installed versions");
        table.set_row_count(4);
        table.set_column_count(3);
        table.set_children(vec![HEADER_ROW, row_id(0), row_id(1), row_id(2)]);
        nodes.push((TABLE, table));
        let mut header_row = Node::new(Role::Row);
        header_row.set_row_index(0);
        header_row.set_children((0..3).map(header_id).collect::<Vec<_>>());
        nodes.push((HEADER_ROW, header_row));
        for (column, label) in COLUMNS.iter().enumerate() {
            let mut header = Node::new(Role::ColumnHeader);
            header.set_label(*label);
            header.set_column_index(column);
            nodes.push((header_id(column), header));
        }
        for data_row in 0..3 {
            let mut row = Node::new(Role::Row);
            row.set_row_index(data_row + 1);
            row.set_children((0..3).map(|c| cell_id(data_row, c)).collect::<Vec<_>>());
            nodes.push((row_id(data_row), row));
            for column in 0..3 {
                // Row index comes from the parent row only.
                let mut cell = Node::new(Role::Cell);
                cell.set_label(format!("r{data_row}c{column}"));
                cell.set_column_index(column);
                nodes.push((cell_id(data_row, column), cell));
            }
        }
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        }
    }

    /// A tree grid (TagCraft's Checker): its rows are tree items, one inside
    /// the other, after a header row.
    #[test]
    fn a_tree_grids_rows_are_its_tree_items() {
        let node = |role: Role, label: &str, row: usize, column: Option<usize>, kids: &[u64]| {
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
                (NodeId(2), node(Role::Row, "", 0, None, &[3, 4])),
                (NodeId(3), node(Role::ColumnHeader, "Issue", 0, Some(0), &[])),
                (NodeId(4), node(Role::ColumnHeader, "Count", 0, Some(1), &[])),
                (NodeId(5), node(Role::TreeItem, "PDF/UA", 1, None, &[6, 7, 8])),
                (NodeId(6), node(Role::Cell, "PDF/UA", 1, Some(0), &[])),
                (NodeId(7), node(Role::Cell, "2 errors", 1, Some(1), &[])),
                (NodeId(8), node(Role::TreeItem, "Title", 2, None, &[9, 10])),
                (NodeId(9), node(Role::Cell, "Title", 2, Some(0), &[])),
                (NodeId(10), node(Role::Cell, "1 error", 2, Some(1), &[])),
            ],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        };
        let adapter = adapter(update);
        let grid = adapter.platform_node(id(&adapter, NodeId(1)));
        assert_eq!(grid.table_n_rows().unwrap(), 2);
        assert_eq!(grid.table_n_columns().unwrap(), 2);
        assert_eq!(
            grid.table_accessible_at(1, 1).unwrap(),
            Some(id(&adapter, NodeId(10)))
        );
        assert_eq!(
            grid.table_column_header(1).unwrap(),
            Some(id(&adapter, NodeId(4)))
        );
        let cell = adapter.platform_node(id(&adapter, NodeId(10)));
        assert!(cell.interfaces().unwrap().contains(Interface::TableCell));
    }

    #[test]
    fn launcher_table_interfaces() {
        let adapter = adapter(launcher_table());
        let table = adapter.platform_node(id(&adapter, TABLE));
        let interfaces = table.interfaces().unwrap();
        assert!(interfaces.contains(Interface::Table));
        assert!(!interfaces.contains(Interface::TableCell));
        let cell = adapter.platform_node(id(&adapter, cell_id(1, 1)));
        let interfaces = cell.interfaces().unwrap();
        assert!(interfaces.contains(Interface::TableCell));
        assert!(!interfaces.contains(Interface::Table));
        let header = adapter.platform_node(id(&adapter, header_id(0)));
        assert!(header.interfaces().unwrap().contains(Interface::TableCell));
        let row = adapter.platform_node(id(&adapter, row_id(0)));
        let interfaces = row.interfaces().unwrap();
        assert!(!interfaces.contains(Interface::TableCell));
        assert!(!interfaces.contains(Interface::Table));
        let root = adapter.platform_node(id(&adapter, ROOT));
        assert!(!root.interfaces().unwrap().contains(Interface::Table));
    }

    #[test]
    fn launcher_table_answers() {
        let adapter = adapter(launcher_table());
        let table = adapter.platform_node(id(&adapter, TABLE));
        // The header row is left out of the row count.
        assert_eq!(table.table_n_rows().unwrap(), 3);
        assert_eq!(table.table_n_columns().unwrap(), 3);
        assert_eq!(table.table_caption().unwrap(), None);
        assert_eq!(table.table_summary().unwrap(), None);
        for data_row in 0..3 {
            for column in 0..3 {
                assert_eq!(
                    table
                        .table_accessible_at(data_row as i32, column as i32)
                        .unwrap(),
                    Some(id(&adapter, cell_id(data_row, column)))
                );
            }
        }
        assert_eq!(table.table_accessible_at(3, 0).unwrap(), None);
        assert_eq!(table.table_accessible_at(0, 3).unwrap(), None);
        assert_eq!(table.table_accessible_at(-1, 0).unwrap(), None);
        assert_eq!(table.table_index_at(2, 1).unwrap(), 7);
        assert_eq!(table.table_index_at(3, 0).unwrap(), -1);
        assert_eq!(table.table_row_at_index(7).unwrap(), 2);
        assert_eq!(table.table_column_at_index(7).unwrap(), 1);
        assert_eq!(table.table_row_extent_at(1, 1).unwrap(), 1);
        assert_eq!(table.table_column_extent_at(1, 1).unwrap(), 1);
        assert_eq!(
            table.table_column_header(1).unwrap(),
            Some(id(&adapter, header_id(1)))
        );
        assert_eq!(table.table_column_header(3).unwrap(), None);
        assert_eq!(table.table_column_description(1).unwrap(), "Version");
        assert_eq!(table.table_row_header(0).unwrap(), None);
        assert_eq!(table.table_row_description(0).unwrap(), "");
        // No selection state: empty and false.
        assert_eq!(table.table_n_selected_rows().unwrap(), 0);
        assert_eq!(table.table_n_selected_columns().unwrap(), 0);
        assert!(table.table_selected_rows().unwrap().is_empty());
        assert!(table.table_selected_columns().unwrap().is_empty());
        assert!(!table.table_is_row_selected(0).unwrap());
        assert!(!table.table_is_column_selected(0).unwrap());
        assert!(!table.table_is_selected(0, 0).unwrap());
        assert!(!table.table_change_selection().unwrap());
        let extents = table.table_row_column_extents_at_index(7).unwrap();
        assert_eq!(
            extents,
            super::CellExtents {
                found: true,
                row: 2,
                column: 1,
                row_span: 1,
                column_span: 1,
                is_selected: false,
            }
        );
        assert!(!table.table_row_column_extents_at_index(9).unwrap().found);
        // A table cell method on the table is an unsupported interface.
        assert!(table.table_cell_position().is_err());
    }

    #[test]
    fn launcher_table_cells() {
        let adapter = adapter(launcher_table());
        let cell = adapter.platform_node(id(&adapter, cell_id(2, 1)));
        assert_eq!(cell.table_cell_position().unwrap(), (2, 1));
        assert_eq!(cell.table_cell_row_span().unwrap(), 1);
        assert_eq!(cell.table_cell_column_span().unwrap(), 1);
        assert_eq!(cell.table_cell_row_column_span().unwrap(), (2, 1, 1, 1));
        assert_eq!(cell.table_cell_table().unwrap(), Some(id(&adapter, TABLE)));
        assert_eq!(
            cell.table_cell_column_header_cells().unwrap(),
            vec![id(&adapter, header_id(1))]
        );
        assert!(cell.table_cell_row_header_cells().unwrap().is_empty());
        let header = adapter.platform_node(id(&adapter, header_id(2)));
        assert_eq!(header.table_cell_position().unwrap(), (-1, 2));
        assert!(header.table_cell_column_header_cells().unwrap().is_empty());
        let table = adapter.platform_node(id(&adapter, TABLE));
        assert!(table.table_n_rows().is_ok());
        let row = adapter.platform_node(id(&adapter, row_id(0)));
        assert!(row.table_n_rows().is_err());
    }

    // A virtualised grid from the prior-work patch: 1 header row and
    // 10,000,000 data rows, of which rows 4,000,001 and 10,000,000
    // (one-based) are in the tree, with a row header in the first column.
    const GRID: NodeId = NodeId(1);
    const G_HEADER_ROW: NodeId = NodeId(2);
    const G_HEADER_A: NodeId = NodeId(3);
    const G_HEADER_B: NodeId = NodeId(4);
    const G_ROW: NodeId = NodeId(5);
    const G_CELL_A: NodeId = NodeId(6);
    const G_CELL_B: NodeId = NodeId(7);
    const G_LAST_ROW: NodeId = NodeId(8);
    const G_LAST_A: NodeId = NodeId(9);
    const G_LAST_B: NodeId = NodeId(10);
    const G_CAPTION: NodeId = NodeId(11);

    fn virtual_grid() -> TreeUpdate {
        let mut grid = Node::new(Role::Grid);
        grid.set_row_count(10_000_001);
        grid.set_column_count(2);
        grid.set_children(vec![G_CAPTION, G_HEADER_ROW, G_ROW, G_LAST_ROW]);
        let mut caption = Node::new(Role::Caption);
        caption.set_label("Orders");
        let mut header_row = Node::new(Role::Row);
        header_row.set_row_index(0);
        header_row.set_children(vec![G_HEADER_A, G_HEADER_B]);
        let header = |label: &str, column: usize| {
            let mut n = Node::new(Role::ColumnHeader);
            n.set_label(label);
            n.set_row_index(0);
            n.set_column_index(column);
            n
        };
        let row = |index: usize, cells: [NodeId; 2], selected: bool| {
            let mut n = Node::new(Role::Row);
            n.set_row_index(index);
            n.set_selected(selected);
            n.set_children(vec![cells[0], cells[1]]);
            n
        };
        let row_header = |index: usize, label: &str| {
            let mut n = Node::new(Role::RowHeader);
            n.set_label(label);
            n.set_row_index(index);
            n.set_column_index(0);
            n
        };
        let cell = |index: usize, selected: bool| {
            let mut n = Node::new(Role::GridCell);
            n.set_row_index(index);
            n.set_column_index(1);
            n.set_selected(selected);
            n
        };
        let mut root = Node::new(Role::Window);
        root.set_children(vec![GRID]);
        TreeUpdate {
            nodes: vec![
                (ROOT, root),
                (GRID, grid),
                (G_CAPTION, caption),
                (G_HEADER_ROW, header_row),
                (G_HEADER_A, header("Order", 0)),
                (G_HEADER_B, header("Total", 1)),
                (G_ROW, row(4_000_001, [G_CELL_A, G_CELL_B], true)),
                (G_CELL_A, row_header(4_000_001, "4000001")),
                (G_CELL_B, cell(4_000_001, true)),
                (G_LAST_ROW, row(10_000_000, [G_LAST_A, G_LAST_B], false)),
                (G_LAST_A, row_header(10_000_000, "10000000")),
                (G_LAST_B, cell(10_000_000, false)),
            ],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: G_CELL_B,
        }
    }

    #[test]
    fn virtual_grid_counts_lookup_and_selection() {
        let adapter = adapter(virtual_grid());
        let grid = adapter.platform_node(id(&adapter, GRID));
        assert_eq!(grid.table_n_rows().unwrap(), 10_000_000);
        assert_eq!(grid.table_n_columns().unwrap(), 2);
        assert_eq!(grid.table_caption().unwrap(), Some(id(&adapter, G_CAPTION)));
        assert_eq!(
            grid.table_accessible_at(4_000_000, 1).unwrap(),
            Some(id(&adapter, G_CELL_B))
        );
        assert_eq!(
            grid.table_accessible_at(9_999_999, 0).unwrap(),
            Some(id(&adapter, G_LAST_A))
        );
        assert_eq!(grid.table_accessible_at(5, 0).unwrap(), None);
        assert_eq!(grid.table_index_at(4_000_000, 1).unwrap(), 8_000_001);
        assert_eq!(grid.table_row_at_index(8_000_001).unwrap(), 4_000_000);
        assert_eq!(grid.table_column_at_index(8_000_001).unwrap(), 1);
        assert_eq!(
            grid.table_row_header(4_000_000).unwrap(),
            Some(id(&adapter, G_CELL_A))
        );
        assert_eq!(grid.table_row_description(9_999_999).unwrap(), "10000000");
        assert_eq!(grid.table_column_description(0).unwrap(), "Order");
        assert_eq!(grid.table_selected_rows().unwrap(), vec![4_000_000]);
        assert!(grid.table_is_selected(4_000_000, 1).unwrap());
        assert_eq!(grid.table_n_selected_columns().unwrap(), 0);
        let cell = adapter.platform_node(id(&adapter, G_CELL_B));
        assert_eq!(cell.table_cell_position().unwrap(), (4_000_000, 1));
        assert_eq!(
            cell.table_cell_column_header_cells().unwrap(),
            vec![id(&adapter, G_HEADER_B)]
        );
        assert_eq!(
            cell.table_cell_row_header_cells().unwrap(),
            vec![id(&adapter, G_CELL_A)]
        );
    }
}
