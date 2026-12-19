// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

// BlindCraft Launcher patch: AT-SPI TableCell, from the AccessKit issue #29 patch set
// (https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055).

//! `org.a11y.atspi.TableCell`. Positions use the table's row numbering
//! (leading column-header rows left out); a cell in a column-header row has
//! row -1.

use accesskit_atspi_common::{FullNodeId, PlatformNode};
use zbus::{fdo, interface, names::OwnedUniqueName};

use crate::atspi::{ObjectId, OwnedObjectAddress};

pub(crate) struct TableCellInterface {
    bus_name: OwnedUniqueName,
    node: PlatformNode,
}

impl TableCellInterface {
    pub fn new(bus_name: OwnedUniqueName, node: PlatformNode) -> Self {
        Self { bus_name, node }
    }

    fn map_error(&self) -> impl '_ + FnOnce(accesskit_atspi_common::Error) -> fdo::Error {
        |error| crate::util::map_error_from_node(&self.node, error)
    }

    fn address(&self, node: FullNodeId) -> OwnedObjectAddress {
        ObjectId::Node {
            adapter: self.node.adapter_id(),
            node,
        }
        .to_address(self.bus_name.inner())
    }
}

#[interface(name = "org.a11y.atspi.TableCell")]
impl TableCellInterface {
    #[zbus(property)]
    fn column_span(&self) -> fdo::Result<i32> {
        self.node.table_cell_column_span().map_err(self.map_error())
    }

    #[zbus(property)]
    fn row_span(&self) -> fdo::Result<i32> {
        self.node.table_cell_row_span().map_err(self.map_error())
    }

    #[zbus(property)]
    fn position(&self) -> fdo::Result<(i32, i32)> {
        self.node.table_cell_position().map_err(self.map_error())
    }

    #[zbus(property)]
    fn table(&self) -> fdo::Result<OwnedObjectAddress> {
        let table = self.node.table_cell_table().map_err(self.map_error())?;
        Ok(match table {
            Some(table) => self.address(table),
            None => OwnedObjectAddress::null(),
        })
    }

    fn get_row_header_cells(&self) -> fdo::Result<Vec<OwnedObjectAddress>> {
        let headers = self
            .node
            .table_cell_row_header_cells()
            .map_err(self.map_error())?;
        Ok(headers.into_iter().map(|id| self.address(id)).collect())
    }

    fn get_column_header_cells(&self) -> fdo::Result<Vec<OwnedObjectAddress>> {
        let headers = self
            .node
            .table_cell_column_header_cells()
            .map_err(self.map_error())?;
        Ok(headers.into_iter().map(|id| self.address(id)).collect())
    }

    /// (success, row, column, row span, column span)
    fn get_row_column_span(&self) -> fdo::Result<(bool, i32, i32, i32, i32)> {
        let (row, column, row_span, column_span) = self
            .node
            .table_cell_row_column_span()
            .map_err(self.map_error())?;
        Ok((true, row, column, row_span, column_span))
    }
}
