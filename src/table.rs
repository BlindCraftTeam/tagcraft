//! Tables that are tables for screen readers too (Section 508 502.3.3): the table with its size, its
//! rows, and each cell with its row, its column and that column's header, so a screen reader's
//! table commands move by row and column and say the headers. Drawn with egui's grid.

use egui::accesskit::Role;
use egui::{Id, Ui, UiBuilder};

/// A table being drawn: [`Table::row`] starts a row, [`Table::cell`] adds the row's next cell.
pub struct Table {
    salt: Id,
    columns: usize,
    row: usize,
    column: usize,
    /// The current row's node.
    parent: Id,
}

impl Table {
    /// Draws a table called `name` with a header row of `columns`. `grid` says how it is laid out.
    pub fn show(ui: &mut Ui, name: &str, columns: &[&str], grid: egui::Grid, rows: impl FnOnce(&mut Ui, &mut Table)) {
        let mut shown = 0;
        let table = Table::area(ui, name, |ui| {
            grid.num_columns(columns.len()).show(ui, |ui| {
                let mut t = Table::start(ui, columns.len());
                t.header(ui, columns, |ui, i| {
                    ui.label(egui::RichText::new(columns[i]).strong());
                });
                rows(ui, &mut t);
                shown = t.end(ui);
            });
        });
        size(ui, table, shown, columns.len());
    }

    /// The part of the window that is the table. Returns its node, for [`size`].
    pub fn area(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) -> Id {
        ui.scope_builder(UiBuilder::new().accessibility_role(Role::Table).accessibility_label(name), add).response.id
    }

    /// A table drawn inside a grid of its own. Its first row is the next [`Table::header`] or
    /// [`Table::row`].
    pub fn start(ui: &Ui, columns: usize) -> Table {
        let salt = ui.unique_id();
        Table { salt, columns, row: 0, column: 0, parent: salt }
    }

    /// The header row: `words` are the headers, each drawn by `add`.
    pub fn header(&mut self, ui: &mut Ui, words: &[&str], mut add: impl FnMut(&mut Ui, usize)) {
        self.begin(ui);
        for (i, w) in words.iter().enumerate() {
            self.add(ui, Role::ColumnHeader, w, |ui| add(ui, i));
        }
    }

    /// Ends the row before, if there is one, and starts the next.
    pub fn row(&mut self, ui: &mut Ui) {
        ui.end_row();
        self.row += 1;
        self.begin(ui);
    }

    fn begin(&mut self, ui: &mut Ui) {
        self.column = 0;
        // takes no room in the grid: its cells do
        let row = ui.new_child(UiBuilder::new().id_salt((self.salt, "row", self.row)).max_rect(ui.available_rect_before_wrap()).accessibility_role(Role::Row));
        self.parent = row.unique_id();
        let index = self.row;
        ui.ctx().accesskit_node_builder(self.parent, |n| n.set_row_index(index));
    }

    /// The row's next cell, holding a control that names itself.
    pub fn cell<R>(&mut self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        self.add(ui, Role::Cell, "", add)
    }

    /// The row's next cell, when its `words` say what the row is about.
    pub fn row_header<R>(&mut self, ui: &mut Ui, words: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
        self.add(ui, Role::RowHeader, words, add)
    }

    /// The row's next cell, holding text that `add` draws.
    pub fn words(&mut self, ui: &mut Ui, words: &str, add: impl FnOnce(&mut Ui)) {
        self.add(ui, Role::Cell, words, add);
    }

    /// The row's next cell, holding only text.
    pub fn text(&mut self, ui: &mut Ui, text: impl Into<egui::WidgetText>) {
        let text = text.into();
        let words = text.text().to_string();
        self.add(ui, Role::Cell, &words, |ui| ui.label(text));
    }

    fn add<R>(&mut self, ui: &mut Ui, role: Role, words: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
        let at = UiBuilder::new().id_salt((self.salt, self.row, self.column)).accessibility_parent(self.parent).accessibility_role(role);
        let cell = ui.scope_builder(at, add);
        let (row, column) = (self.row, self.column);
        ui.ctx().accesskit_node_builder(cell.response.id, |n| {
            n.set_row_index(row);
            n.set_column_index(column);
            // the cell's own name: what a screen reader's table commands and headers say
            if !words.is_empty() {
                n.set_label(words);
            }
        });
        self.column += 1;
        debug_assert!(self.column <= self.columns.max(1), "more cells than columns");
        cell.inner
    }

    /// Ends the last row. Returns how many rows there are, the header row included.
    pub fn end(self, ui: &mut Ui) -> usize {
        ui.end_row();
        self.row + 1
    }
}

/// The header row of a table that isn't laid out in a grid: `add` draws it and calls the function
/// it is given for each header (its column and words).
pub fn header_row(ui: &mut Ui, add: impl FnOnce(&mut Ui, &dyn Fn(&mut Ui, usize, &str))) {
    let row = ui.scope_builder(UiBuilder::new().accessibility_role(Role::Row), |ui| {
        ui.horizontal(|ui| add(ui, &|ui, column, words| {
            let cell = ui.scope_builder(UiBuilder::new().accessibility_role(Role::ColumnHeader).accessibility_label(words), |ui| ui.label(egui::RichText::new(words).strong()));
            ui.ctx().accesskit_node_builder(cell.response.id, |n| {
                n.set_row_index(0);
                n.set_column_index(column);
            });
        }));
    });
    ui.ctx().accesskit_node_builder(row.response.id, |n| n.set_row_index(0));
}

/// Gives a row that is drawn as one control (`row`, at `rect`) its place in the table and, while it
/// is in view, its cells for screen readers.
pub fn row_cells(ui: &mut Ui, row: Id, rect: egui::Rect, index: usize, words: &[&str]) {
    if ui.ctx().accesskit_node_builder(row, |n| n.set_row_index(index)).is_none() || !ui.is_rect_visible(rect) {
        return;
    }
    for (column, words) in words.iter().enumerate() {
        let at = UiBuilder::new().id_salt((row, column)).max_rect(rect).accessibility_parent(row).accessibility_role(Role::Cell).accessibility_label(*words);
        let cell = ui.new_child(at).unique_id();
        ui.ctx().accesskit_node_builder(cell, |n| {
            n.set_row_index(index);
            n.set_column_index(column);
        });
    }
}

/// As `row_cells`, for a row (`row`) whose first cell is the control that takes focus (`first`):
/// that control is given its place as a cell, and the other columns get cells after it.
pub fn row_cells_after(ui: &mut Ui, row: Id, first: Id, rect: egui::Rect, index: usize, words: &[&str]) {
    ui.ctx().accesskit_node_builder(row, |n| n.set_row_index(index));
    let placed = ui.ctx().accesskit_node_builder(first, |n| {
        n.set_role(Role::Cell);
        n.set_row_index(index);
        n.set_column_index(0);
    });
    if placed.is_none() || !ui.is_rect_visible(rect) {
        return;
    }
    for (column, words) in words.iter().enumerate().skip(1) {
        let at = UiBuilder::new().id_salt((row, column)).max_rect(rect).accessibility_parent(row).accessibility_role(Role::Cell).accessibility_label(*words);
        let cell = ui.new_child(at).unique_id();
        ui.ctx().accesskit_node_builder(cell, |n| {
            n.set_row_index(index);
            n.set_column_index(column);
        });
    }
}

/// The table's size, for a screen reader's table commands.
pub fn size(ui: &Ui, table: Id, rows: usize, columns: usize) {
    ui.ctx().accesskit_node_builder(table, |n| {
        n.set_row_count(rows);
        n.set_column_count(columns);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Node, NodeId};

    #[test]
    fn a_table_has_rows_cells_and_headers() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            Table::show(ui, "Role map", &["Structure type", "Role"], egui::Grid::new("t"), |ui, t| {
                for (a, b) in [("Head", "H1"), ("Body", "P")] {
                    t.row(ui);
                    t.text(ui, a);
                    t.cell(ui, |ui| {
                        let _ = ui.button(b);
                    });
                }
            });
        });
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.unwrap().nodes;
        let get = |id: &NodeId| -> &Node { &nodes.iter().find(|(i, _)| i == id).unwrap().1 };
        fn all<'a>(get: &dyn Fn(&NodeId) -> &'a Node, n: &'a Node, role: &[Role]) -> Vec<&'a Node> {
            n.children().iter().flat_map(|c| {
                let c = get(c);
                if role.contains(&c.role()) { vec![c] } else { all(get, c, role) }
            }).collect()
        }
        let table = nodes.iter().find(|(_, n)| n.role() == Role::Table).map(|(_, n)| n).unwrap();
        assert_eq!((table.label(), table.row_count(), table.column_count()), (Some("Role map"), Some(3), Some(2)));
        let rows = all(&get, table, &[Role::Row]);
        assert_eq!(rows.iter().map(|r| r.row_index()).collect::<Vec<_>>(), [Some(0), Some(1), Some(2)]);
        assert_eq!(all(&get, rows[0], &[Role::ColumnHeader]).len(), 2);
        for r in &rows[1..] {
            let cells = all(&get, r, &[Role::Cell]);
            assert_eq!(cells.iter().map(|c| (c.row_index(), c.column_index())).collect::<Vec<_>>(), [(r.row_index(), Some(0)), (r.row_index(), Some(1))]);
            assert_eq!(all(&get, cells[1], &[Role::Button]).len(), 1);
        }
    }

    /// Rows drawn as one control each, one inside the other, as in the Checker.
    #[test]
    fn rows_drawn_as_controls_have_cells() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let ids = [Id::unique("a"), Id::unique("b")];
        let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: screen, ..Default::default() }, |ui| {
            let t = ui.scope_builder(UiBuilder::new().accessibility_role(Role::TreeGrid), |ui| {
                header_row(ui, |ui, header| {
                    header(ui, 0, "Issue");
                    header(ui, 1, "Count");
                });
                for i in 0..2 {
                    crate::app::tree_row_under(ui, (i == 1).then_some(ids[0]), |ui| {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 20.0), egui::Sense::hover());
                        let r = ui.interact(rect, ids[i], egui::Sense::click());
                        r.widget_info(|| egui::WidgetInfo::labeled(Role::TreeItem, true, "Fonts: 2 errors"));
                        row_cells(ui, ids[i], rect, i + 1, &["Fonts", "2 errors"]);
                    });
                }
            });
            size(ui, t.response.id, 3, 2);
        });
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.unwrap().nodes;
        assert_eq!(nodes.iter().filter(|(_, n)| n.role() == Role::ColumnHeader).count(), 2);
        for (i, id) in ids.iter().enumerate() {
            let row = &nodes.iter().find(|(n, _)| *n == id.accesskit_id()).unwrap().1;
            let cells: Vec<&Node> = row.children().iter().map(|c| &nodes.iter().find(|(n, _)| n == c).unwrap().1).filter(|n| n.role() == Role::Cell).collect();
            assert_eq!(cells.iter().map(|c| (c.label(), c.row_index(), c.column_index())).collect::<Vec<_>>(), [(Some("Fonts"), Some(i + 1), Some(0)), (Some("2 errors"), Some(i + 1), Some(1))]);
        }
    }
    /// A row whose first cell is the control that takes focus, as in the Checker on Linux.
    #[test]
    fn a_rows_focus_can_be_its_first_cell() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let ids = [Id::unique("first-a"), Id::unique("first-b")];
        let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: screen, ..Default::default() }, |ui| {
            ui.scope_builder(UiBuilder::new().accessibility_role(Role::TreeGrid), |ui| {
                for i in 0..2 {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 20.0), egui::Sense::hover());
                    let row = ui.new_child(UiBuilder::new().scope_id(ids[i].with("row")).max_rect(rect).accessibility_role(Role::Row));
                    let r = row.interact(rect, ids[i], egui::Sense::click());
                    r.widget_info(|| egui::WidgetInfo::labeled(Role::TreeItem, true, "Fonts"));
                    row_cells_after(ui, ids[i].with("row"), ids[i], rect, i + 1, &["Fonts", "2 errors"]);
                }
            });
        });
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.unwrap().nodes;
        for (i, id) in ids.iter().enumerate() {
            let row = &nodes.iter().find(|(n, _)| *n == id.with("row").accesskit_id()).unwrap().1;
            assert_eq!((row.role(), row.row_index()), (Role::Row, Some(i + 1)));
            let cells: Vec<&Node> = row.children().iter().map(|c| &nodes.iter().find(|(n, _)| n == c).unwrap().1).collect();
            assert_eq!(cells.iter().map(|c| (c.role(), c.label(), c.column_index())).collect::<Vec<_>>(), [(Role::Cell, Some("Fonts"), Some(0)), (Role::Cell, Some("2 errors"), Some(1))]);
            assert_eq!(row.children()[0], id.accesskit_id());
        }
    }
}
