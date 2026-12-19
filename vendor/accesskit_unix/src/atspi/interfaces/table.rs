// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

// BlindCraft Launcher patch: AT-SPI Table, from the AccessKit issue #29 patch set
// (https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055).

//! `org.a11y.atspi.Table`. Rows and columns are zero-based, with leading
//! column-header rows left out (they are the column headers); counts beyond
//! `i32::MAX` are clamped, and `GetIndexAt` returns -1 where
//! `row * NColumns + column` does not fit in an `int32`. Cells not in the
//! tree (outside a virtualised grid's viewport) are the null object.

use accesskit_atspi_common::{FullNodeId, PlatformNode};
use zbus::{fdo, interface, names::OwnedUniqueName};

use crate::atspi::{ObjectId, OwnedObjectAddress};

pub(crate) struct TableInterface {
    bus_name: OwnedUniqueName,
    node: PlatformNode,
}

impl TableInterface {
    pub fn new(bus_name: OwnedUniqueName, node: PlatformNode) -> Self {
        Self { bus_name, node }
    }

    fn map_error(&self) -> impl '_ + FnOnce(accesskit_atspi_common::Error) -> fdo::Error {
        |error| crate::util::map_error_from_node(&self.node, error)
    }

    fn address(&self, node: Option<FullNodeId>) -> OwnedObjectAddress {
        let id = node.map(|node| ObjectId::Node {
            adapter: self.node.adapter_id(),
            node,
        });
        super::optional_object_address(&self.bus_name, id).0
    }
}

#[interface(name = "org.a11y.atspi.Table")]
impl TableInterface {
    #[zbus(property, name = "NRows")]
    fn n_rows(&self) -> fdo::Result<i32> {
        self.node.table_n_rows().map_err(self.map_error())
    }

    #[zbus(property, name = "NColumns")]
    fn n_columns(&self) -> fdo::Result<i32> {
        self.node.table_n_columns().map_err(self.map_error())
    }

    #[zbus(property)]
    fn caption(&self) -> fdo::Result<OwnedObjectAddress> {
        let caption = self.node.table_caption().map_err(self.map_error())?;
        Ok(self.address(caption))
    }

    #[zbus(property)]
    fn summary(&self) -> fdo::Result<OwnedObjectAddress> {
        let summary = self.node.table_summary().map_err(self.map_error())?;
        Ok(self.address(summary))
    }

    #[zbus(property, name = "NSelectedRows")]
    fn n_selected_rows(&self) -> fdo::Result<i32> {
        self.node.table_n_selected_rows().map_err(self.map_error())
    }

    #[zbus(property, name = "NSelectedColumns")]
    fn n_selected_columns(&self) -> fdo::Result<i32> {
        self.node
            .table_n_selected_columns()
            .map_err(self.map_error())
    }

    fn get_accessible_at(&self, row: i32, column: i32) -> fdo::Result<(OwnedObjectAddress,)> {
        let cell = self
            .node
            .table_accessible_at(row, column)
            .map_err(self.map_error())?;
        Ok((self.address(cell),))
    }

    fn get_index_at(&self, row: i32, column: i32) -> fdo::Result<i32> {
        self.node
            .table_index_at(row, column)
            .map_err(self.map_error())
    }

    fn get_row_at_index(&self, index: i32) -> fdo::Result<i32> {
        self.node
            .table_row_at_index(index)
            .map_err(self.map_error())
    }

    fn get_column_at_index(&self, index: i32) -> fdo::Result<i32> {
        self.node
            .table_column_at_index(index)
            .map_err(self.map_error())
    }

    fn get_row_description(&self, row: i32) -> fdo::Result<String> {
        self.node
            .table_row_description(row)
            .map_err(self.map_error())
    }

    fn get_column_description(&self, column: i32) -> fdo::Result<String> {
        self.node
            .table_column_description(column)
            .map_err(self.map_error())
    }

    fn get_row_extent_at(&self, row: i32, column: i32) -> fdo::Result<i32> {
        self.node
            .table_row_extent_at(row, column)
            .map_err(self.map_error())
    }

    fn get_column_extent_at(&self, row: i32, column: i32) -> fdo::Result<i32> {
        self.node
            .table_column_extent_at(row, column)
            .map_err(self.map_error())
    }

    fn get_row_header(&self, row: i32) -> fdo::Result<(OwnedObjectAddress,)> {
        let header = self.node.table_row_header(row).map_err(self.map_error())?;
        Ok((self.address(header),))
    }

    fn get_column_header(&self, column: i32) -> fdo::Result<(OwnedObjectAddress,)> {
        let header = self
            .node
            .table_column_header(column)
            .map_err(self.map_error())?;
        Ok((self.address(header),))
    }

    fn get_selected_rows(&self) -> fdo::Result<Vec<i32>> {
        self.node.table_selected_rows().map_err(self.map_error())
    }

    fn get_selected_columns(&self) -> fdo::Result<Vec<i32>> {
        self.node.table_selected_columns().map_err(self.map_error())
    }

    fn is_row_selected(&self, row: i32) -> fdo::Result<bool> {
        self.node
            .table_is_row_selected(row)
            .map_err(self.map_error())
    }

    fn is_column_selected(&self, column: i32) -> fdo::Result<bool> {
        self.node
            .table_is_column_selected(column)
            .map_err(self.map_error())
    }

    fn is_selected(&self, row: i32, column: i32) -> fdo::Result<bool> {
        self.node
            .table_is_selected(row, column)
            .map_err(self.map_error())
    }

    fn add_row_selection(&self, _row: i32) -> fdo::Result<bool> {
        self.node.table_change_selection().map_err(self.map_error())
    }

    fn add_column_selection(&self, _column: i32) -> fdo::Result<bool> {
        self.node.table_change_selection().map_err(self.map_error())
    }

    fn remove_row_selection(&self, _row: i32) -> fdo::Result<bool> {
        self.node.table_change_selection().map_err(self.map_error())
    }

    fn remove_column_selection(&self, _column: i32) -> fdo::Result<bool> {
        self.node.table_change_selection().map_err(self.map_error())
    }

    /// (success, row, column, row extents, column extents, is selected)
    fn get_row_column_extents_at_index(
        &self,
        index: i32,
    ) -> fdo::Result<(bool, i32, i32, i32, i32, bool)> {
        let extents = self
            .node
            .table_row_column_extents_at_index(index)
            .map_err(self.map_error())?;
        Ok((
            extents.found,
            extents.row,
            extents.column,
            extents.row_span,
            extents.column_span,
            extents.is_selected,
        ))
    }
}
