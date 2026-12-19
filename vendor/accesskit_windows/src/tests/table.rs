// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

// BlindCraft table patch (see vendor/README.md), adapted from the AccessKit
// #29 patch's `adapters/windows/src/tests/table.rs`.

//! The Grid, Table, GridItem and TableItem patterns, read through the UIA
//! client as a screen reader reads them.

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use windows::{
    Win32::{Foundation::E_INVALIDARG, System::Variant::VARIANT, UI::Accessibility::*},
    core::*,
};

use super::Scope;

const WINDOW_TITLE: &str = "Table test";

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

/// The launcher's convention: a header row at `row_index` 0, data rows at 1
/// and 2, `row_count` 3, three columns. The first column holds row headers;
/// row 2's second cell spans the last two columns.
fn get_initial_state() -> TreeUpdate {
    let mut table = Node::new(Role::Grid);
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
        n.add_action(Action::Focus);
        n
    };
    let mut selected = cell(Role::GridCell, "1.21", 1);
    selected.set_selected(true);
    let mut wide = cell(Role::GridCell, "Both", 1);
    wide.set_column_span(2);
    let mut root = Node::new(Role::Window);
    root.set_children(vec![TABLE]);
    TreeUpdate {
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
            (ROW_1_VERSION, selected),
            (ROW_1_SIZE, cell(Role::GridCell, "40 MB", 2)),
            (ROW_2, row(2, vec![ROW_2_NAME, ROW_2_WIDE])),
            (ROW_2_NAME, cell(Role::RowHeader, "Forge", 0)),
            (ROW_2_WIDE, wide),
        ],
        tree: Some(TreeInfo::new(ROOT)),
        tree_id: TreeId::ROOT,
        focus: ROW_1_VERSION,
    }
}

struct TableActivationHandler;

impl ActivationHandler for TableActivationHandler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(get_initial_state())
    }
}

struct NullActionHandler;

impl ActionHandler for NullActionHandler {
    fn do_action(&mut self, _request: ActionRequest) {}
}

fn scope<F>(f: F) -> Result<()>
where
    F: FnOnce(&Scope) -> Result<()>,
{
    super::scope(WINDOW_TITLE, TableActivationHandler, NullActionHandler, f)
}

fn find(s: &Scope, property: UIA_PROPERTY_ID, value: VARIANT) -> Result<IUIAutomationElement> {
    let root = unsafe { s.uia.ElementFromHandle(s.window.0) }?;
    let condition = unsafe { s.uia.CreatePropertyCondition(property, &value) }?;
    unsafe { root.FindFirst(TreeScope_Descendants, &condition) }
}

fn find_by_name(s: &Scope, name: &str) -> Result<IUIAutomationElement> {
    find(s, UIA_NamePropertyId, BSTR::from(name).into())
}

fn name(element: &IUIAutomationElement) -> String {
    unsafe { element.CurrentName() }.unwrap().to_string()
}

fn names(array: &IUIAutomationElementArray) -> Vec<String> {
    let length = unsafe { array.Length() }.unwrap();
    (0..length)
        .map(|i| name(&unsafe { array.GetElement(i) }.unwrap()))
        .collect()
}

#[test]
fn grid_and_table_patterns() -> Result<()> {
    scope(|s| {
        let grid = find_by_name(s, "Versions")?;
        assert_eq!(
            unsafe { grid.CurrentControlType() }?,
            UIA_DataGridControlTypeId
        );
        let grid_pattern: IUIAutomationGridPattern =
            unsafe { grid.GetCurrentPatternAs(UIA_GridPatternId) }?;
        // The header row is not a grid row.
        assert_eq!(unsafe { grid_pattern.CurrentRowCount() }?, 2);
        assert_eq!(unsafe { grid_pattern.CurrentColumnCount() }?, 3);

        assert_eq!(name(&unsafe { grid_pattern.GetItem(0, 1) }?), "1.21");
        assert_eq!(name(&unsafe { grid_pattern.GetItem(0, 0) }?), "Fabric");
        // A spanning cell answers for every column it covers.
        assert_eq!(name(&unsafe { grid_pattern.GetItem(1, 1) }?), "Both");
        assert_eq!(name(&unsafe { grid_pattern.GetItem(1, 2) }?), "Both");
        // Outside the grid: E_INVALIDARG.
        assert_eq!(
            unsafe { grid_pattern.GetItem(2, 0) }.unwrap_err().code(),
            E_INVALIDARG
        );
        assert_eq!(
            unsafe { grid_pattern.GetItem(0, 3) }.unwrap_err().code(),
            E_INVALIDARG
        );

        let table: IUIAutomationTablePattern =
            unsafe { grid.GetCurrentPatternAs(UIA_TablePatternId) }?;
        assert_eq!(
            unsafe { table.CurrentRowOrColumnMajor() }?,
            RowOrColumnMajor_RowMajor
        );
        let headers = unsafe { table.GetCurrentColumnHeaders() }?;
        assert_eq!(names(&headers), ["Name", "Version", "Size"]);
        assert_eq!(
            unsafe { headers.GetElement(0)?.CurrentControlType() }?,
            UIA_HeaderItemControlTypeId
        );
        let row_headers = unsafe { table.GetCurrentRowHeaders() }?;
        assert_eq!(names(&row_headers), ["Fabric", "Forge"]);

        let selection: IUIAutomationSelectionPattern =
            unsafe { grid.GetCurrentPatternAs(UIA_SelectionPatternId) }?;
        let selected = unsafe { selection.GetCurrentSelection() }?;
        assert_eq!(names(&selected), ["1.21"]);
        Ok(())
    })
}

#[test]
fn grid_item_and_table_item_patterns() -> Result<()> {
    scope(|s| {
        let grid = find_by_name(s, "Versions")?;
        let cell = find_by_name(s, "1.21")?;
        assert_eq!(
            unsafe { cell.CurrentControlType() }?,
            UIA_DataItemControlTypeId
        );
        let item: IUIAutomationGridItemPattern =
            unsafe { cell.GetCurrentPatternAs(UIA_GridItemPatternId) }?;
        assert_eq!(unsafe { item.CurrentRow() }?, 0);
        assert_eq!(unsafe { item.CurrentColumn() }?, 1);
        assert_eq!(unsafe { item.CurrentRowSpan() }?, 1);
        assert_eq!(unsafe { item.CurrentColumnSpan() }?, 1);
        let containing = unsafe { item.CurrentContainingGrid() }?;
        assert!(bool::from(unsafe {
            s.uia.CompareElements(&containing, &grid)
        }?));

        let table_item: IUIAutomationTableItemPattern =
            unsafe { cell.GetCurrentPatternAs(UIA_TableItemPatternId) }?;
        assert_eq!(
            names(&unsafe { table_item.GetCurrentColumnHeaderItems() }?),
            ["Version"]
        );
        assert_eq!(
            names(&unsafe { table_item.GetCurrentRowHeaderItems() }?),
            ["Fabric"]
        );

        // A cell spanning two columns gets both columns' headers.
        let wide = find_by_name(s, "Both")?;
        let item: IUIAutomationGridItemPattern =
            unsafe { wide.GetCurrentPatternAs(UIA_GridItemPatternId) }?;
        assert_eq!(unsafe { item.CurrentRow() }?, 1);
        assert_eq!(unsafe { item.CurrentColumn() }?, 1);
        assert_eq!(unsafe { item.CurrentColumnSpan() }?, 2);
        let table_item: IUIAutomationTableItemPattern =
            unsafe { wide.GetCurrentPatternAs(UIA_TableItemPatternId) }?;
        assert_eq!(
            names(&unsafe { table_item.GetCurrentColumnHeaderItems() }?),
            ["Version", "Size"]
        );
        assert_eq!(
            names(&unsafe { table_item.GetCurrentRowHeaderItems() }?),
            ["Forge"]
        );

        // Column headers are the table's header items, not grid items, and
        // their row is the table's Header.
        let header = find_by_name(s, "Name")?;
        assert_eq!(
            unsafe { header.CurrentControlType() }?,
            UIA_HeaderItemControlTypeId
        );
        assert!(
            unsafe {
                header.GetCurrentPatternAs::<IUIAutomationGridItemPattern>(UIA_GridItemPatternId)
            }
            .is_err()
        );
        let walker = unsafe { s.uia.RawViewWalker() }?;
        let header_row = unsafe { walker.GetParentElement(&header) }?;
        assert_eq!(
            unsafe { header_row.CurrentControlType() }?,
            UIA_HeaderControlTypeId
        );
        let data_row = unsafe { walker.GetParentElement(&cell) }?;
        assert_eq!(
            unsafe { data_row.CurrentControlType() }?,
            UIA_DataItemControlTypeId
        );
        Ok(())
    })
}
