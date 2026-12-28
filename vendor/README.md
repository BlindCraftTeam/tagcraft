# Patched crates

These are the BlindCraft Launcher's patched AccessKit crates (its `vendor/` folder), with two more
changes for TagCraft in `accesskit_atspi_common`.

`accesskit_atspi_common` 0.21.2 from crates.io (MIT OR Apache-2.0, by the AccessKit authors), with
these changes in `src/node.rs`:

- A node's level is passed on to AT-SPI as the `level` attribute, so screen readers on Linux announce
  "heading level 2" and "tree level 1". Without it, Orca says only "heading". AccessKit counts levels
  from 0 and AT-SPI from 1, so 1 is added (TagCraft's change; the Windows adapter already adds 1 for
  UI Automation).
- A node's open or closed state (`expanded`) is passed on as AT-SPI's Expandable and Expanded states,
  so Orca says "expanded" or "collapsed" for tree items (TagCraft's change).
- A node's own size of set comes first, before its containers' (TagCraft's change, also made in
  `accesskit_windows`). Looking only at containers gives a tree item nested in another tree item the
  number of its parent's siblings, so NVDA said "1 of 1" for the first of nine tags.
- Labels are passed on as AT-SPI relations both ways: LabelledBy on a control, LabelFor on its label
  (TagCraft's change; upstream passes on only ControllerFor). Without LabelFor, Orca takes a visible
  label of three or more words for loose text and reads it in the dialog's name ("Embed Fonts dialog
  Search the installed fonts:").

Remove these patches once an AccessKit release does the same.

- A tree grid's rows are its tree items, one inside the other (`is_row_role` in `src/table_tree.rs`,
  and in `accesskit_windows`'s `src/table.rs`; TagCraft's change). Before, only `Row` nodes were rows,
  so a tree with columns, like TagCraft's Checker, was a table without cells. (On Linux the Checker's
  rows are now `Row` nodes whose first cell takes focus, because Orca's table commands start from the
  cell that has focus; Windows and the Mac still use this.)

In `accesskit_windows`, `src/node.rs` also gives a node's own size of set before its containers' (see
above), for UI Automation's SizeOfSet. A divider that takes a new value (`Role::Splitter` with
`SetValue`) says it can be set; AccessKit counts every one as read-only.

## accesskit_windows: UI Automation table patterns, and a tree item's size of set

`accesskit_windows` 0.35.3 from crates.io (MIT OR Apache-2.0, by the AccessKit authors), with UI
Automation's Grid, Table, GridItem and TableItem patterns added. Upstream 0.35.3 has none of them, so
NVDA and Narrator can't move through an AccessKit table by row and column (Ctrl+Alt+arrows) or say a
cell's headers ("row 3, column 2, Version").

What changed:

- `src/table.rs` (new): the table structure, read from `accesskit_consumer::NodeRef` through a
  `TableNode` extension trait. A table is a `Table`, `Grid`, `TreeGrid` or `ListGrid` node; its rows are
  `Row` nodes and its cells are `Cell`, `GridCell`, `ColumnHeader` and `RowHeader` nodes, looking through
  `RowGroup` and `GenericContainer` wrappers.
- `src/node.rs`: the four patterns in `GetPatternProvider` (the `patterns!` list), the providers on
  `PlatformNode`, and control types: a table's header row is Header, `ColumnHeader` and `RowHeader` are
  HeaderItem (upstream: DataItem). A table's Selection pattern lists its selected cells.
- `src/util.rs`: `RowOrColumnMajor` as a property value, and `saturating_i32`.
- `src/tests/table.rs` (new) and the tests at the end of `src/table.rs`.

Row convention: the leading rows made only of `ColumnHeader` cells are the table's header, not grid
rows. Grid.RowCount is `row_count` less those rows, and GridItem.Row is `row_index` less them. With the
header row at `row_index` 0 and data rows at 1..=N (`row_count` N + 1), RowCount is N and the row at
`row_index` 1 is grid row 0. Column headers are reached through Table.GetColumnHeaders and each cell's
TableItem.GetColumnHeaderItems (headers whose columns overlap the cell's `column_index` and
`column_span`); row headers likewise by rows.

Source of the approach: the patch set on AccessKit issue #29
(https://github.com/AccessKit/accesskit/issues/29,
https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055), files
`accesskit_windows.patch` and `accesskit_consumer/src/table.rs`, ported from AccessKit `main` to 0.35.3
with the consumer part moved into this crate. Its custom-action and heading-level parts are not
included. Remove this patch once an AccessKit release ships table patterns on Windows.

## AT-SPI Table and TableCell (`accesskit_atspi_common` 0.21.2 and `accesskit_unix` 0.24.2)

`accesskit_unix` is an unchanged copy of 0.24.2 from crates.io (MIT OR Apache-2.0, by the AccessKit
authors) apart from this patch. Both crates are patched together: if `accesskit_atspi_common` offered
the interfaces and `accesskit_unix` did not serve them, Orca would ask for an interface nobody answers.

What: AccessKit tables now offer `org.a11y.atspi.Table` (on `Table`, `Grid`, `TreeGrid` and `ListGrid`
nodes) and `org.a11y.atspi.TableCell` (on `Cell`, `GridCell`, `ColumnHeader` and `RowHeader` nodes inside
a `Row` of such a table). Rows and cells are found through `RowGroup` and `GenericContainer` wrappers.

- `accesskit_atspi_common/src/table_tree.rs`: table structure (rows, header rows, counts, cell lookup,
  header cells), as an extension trait on the consumer's `NodeRef`.
- `accesskit_atspi_common/src/table.rs`: the `PlatformNode` methods behind each D-Bus member, and tests.
- `accesskit_atspi_common/src/node.rs`, `lib.rs`, `adapter.rs`: the two interfaces are added to a node's
  interface set; `resolve_node` and a test-only `full_node_id` helper.
- `accesskit_unix/src/atspi/interfaces/table.rs`, `table_cell.rs`, `mod.rs`, `bus.rs`: the D-Bus
  interfaces, registered and unregistered with the others.

Why: without them Orca cannot move through an AccessKit table by row and column or speak column headers.

Row convention: AT-SPI counts data rows only. Leading rows made only of `ColumnHeader` cells are left
out of the row count and row numbers and are reached through `GetColumnHeader` and
`GetColumnHeaderCells`. A table with `row_count` 6 and its header row at `row_index` 0 has `NRows` 5, and
the data row with `row_index` 3 is AT-SPI row 2 (Orca: "row 3 of 5"). A header cell's `Position` row is
-1. Cells take their row from their own `row_index`, else from the parent `Row`'s `row_index`, else from
the row's place in the tree; columns from `column_index`, else from their place in the row. Spans
default to 1. Caption is a `Caption` child of the table if there is one, else the null object; Summary
is always the null object. Selection is read from `selected` on rows and data cells, so a table with
no selection answers empty lists and false; the Add/Remove selection methods return false.

Source of the approach: the AccessKit issue #29 patch set,
https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055 (`accesskit_consumer.patch`,
`accesskit_atspi_common.patch`, `accesskit_unix.patch`), adapted to these versions. Its consumer
helpers live inside `accesskit_atspi_common` here, so `accesskit_consumer` is not vendored. Its
custom-action and heading-level changes are not included.

Remove this patch, and the `accesskit_unix` copy, once an AccessKit release ships Table and TableCell.

## No "selection changed" for a list that has just appeared (`accesskit_atspi_common` and `accesskit_windows`)

Upstream sends "selection changed" (AT-SPI `object:selection-changed`; UI Automation
`SelectionItem_ElementSelected` and `IsSelected` changed) whenever a selected item is added, even
when its whole list was added in the same update. A list that has just appeared hasn't changed
its selection. Orca announced the selected tab of every new tab list (each time a page was shown
or a details panel closed), right after the control that had focus, so the person heard where
they were and then a tab they weren't on. Found with Orca 51.2's debug log, 2026-12-15.

- `accesskit_atspi_common/src/adapter.rs`, `emit_selection_changed`: skips containers in
  `added_nodes` (nodes added in this update), as it already skipped removed ones.
- `accesskit_windows/src/adapter.rs`: the change handler records the nodes added in this update
  (`added_nodes`, filled in `node_added`), and `enqueue_selection_changes` skips a container among
  them. Heard with NVDA on Windows 10, 2026-12-26: opening a dialog or the manual names no tab.

A selection that changes in a list that was already there is announced as before.

## Focus on a newly selected item is said once (`accesskit_windows`)

Upstream sends both a focus event and `SelectionItem_ElementSelected` when an item is selected as focus
moves to it (an arrow key on a tab). Narrator reads both, so it said every tab twice ("Content tab
item, 2 of 6, selected"). `src/adapter.rs` keeps the node focus moved to in the update
(`newly_focused`) and sends only the focus event for it, and for a tab that has focus already (a tab
can be selected in the update after focus came to it, and for one update two tabs can count as
selected); `IsSelected` changed is still sent.

## accesskit_macos: tree and heading levels, open and closed

`accesskit_macos` 0.27.2 from crates.io (MIT OR Apache-2.0, by the AccessKit authors), with these
changes for VoiceOver, all TagCraft's:

- `src/node.rs`: a tree item's number in its outline (`accessibilityIndex`, its position in set,
  counted from 0), its level (`accessibilityDisclosureLevel`, counted from 0) and whether it is open
  (`isAccessibilityDisclosed`); taking the selection off a tree item isn't a click on it; a
  heading's level as its value, counted from 1.
- `src/event.rs`: "row expanded" and "row collapsed" when a tree item opens or closes; "menu opened"
  and "menu closed" when a menu does, so VoiceOver says "Menu, 3 items".
- `src/node.rs`, `TablePart`: a table, its rows and its cells give macOS their size
  (`accessibilityRowCount`, `accessibilityColumnCount`), rows, column and row headers, each cell's
  place (`accessibilityRowIndexRange`, `accessibilityColumnIndexRange`) and the cell at a place
  (`accessibilityCellForColumn:row:`), so VoiceOver moves by row and column and says the headers. The
  structure comes from `src/table.rs`, the same as `accesskit_atspi_common`'s `table_tree.rs`. These
  methods are in a class of their own: with them in `PlatformNode`, VoiceOver no longer went into an
  outline, even though `isAccessibilitySelectorAllowed` refused them there.

Remove this patch once an AccessKit release does the same.

## A closed dialog could crash the app while a screen reader ran (`accesskit_windows`)

When an event is raised, UI Automation collects the properties each client asked to have cached with
it. If a provider answers `ProviderDescription` with an error, UI Automation stops there, leaves the
rest of its list unfilled and then clears all of it with `VariantClear`: an access violation in
`oleaut32.dll` whenever that memory held something. NVDA caches `ProviderDescription` with every event
(`baseCachePropertyIDs`), and upstream answers "element not available" for every property of a node
that's gone, which is always the case for the "window closed" event of a removed dialog.

- `src/node.rs`, `GetPropertyValue`: a node that's gone has an empty `ProviderDescription`, not an error.

Found 2026-12-25 with NVDA on Windows 10 from the crash's stack and Microsoft's symbols. Proved by
filling the free memory with bad values before each event: without the change the first closed dialog
crashes the app. Remove this once an AccessKit release does the same.

## Only the events a client listens for (`accesskit_windows`)

AccessKit pull request 917 (https://github.com/AccessKit/accesskit/pull/917, merged 2026-12-19), as
merged: `src/adapter.rs`, `src/context.rs`, `src/node.rs` and `src/util.rs`. Upstream 0.35.3 raises
every event and panics when an older Windows refuses a property it doesn't know (issue 912). Remove this
once an AccessKit release includes it.
