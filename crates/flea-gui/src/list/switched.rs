//! ui.json "columns" and "columnOrder": which optional columns a list shows, and the order it draws them in.
use super::Column;
use flea::{jsondoc::Json, uistate::column_order};

/// Every optional column left to right. A narrow pane drops the shown ones from the right end of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnOrder([Column; 5]);

impl Default for ColumnOrder {
    fn default() -> Self {
        Self(Column::ALL)
    }
}

impl ColumnOrder {
    pub fn from_settings(data: &Json) -> Self {
        let keys = column_order(data.get("columnOrder"));
        let mut order = Column::ALL;
        order.sort_by_key(|column| keys.iter().position(|key| *key == column.key()));
        Self(order)
    }

    pub fn columns(self) -> std::array::IntoIter<Column, 5> {
        self.0.into_iter()
    }

    /// The same order with one column moved to its left end.
    pub fn led_by(mut self, first: Column) -> Self {
        self.0.sort_by_key(|column| *column != first);
        self
    }
}

/// The columns the user switched on, ui.json "columns"; a fresh install shows the name, size and date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switched {
    shown: [bool; 5],
    order: ColumnOrder,
}

impl Default for Switched {
    fn default() -> Self {
        Self {
            shown: [false, true, true, false, false],
            order: ColumnOrder::default(),
        }
    }
}

impl Switched {
    /// ViewState.columns: an array names what is shown, and anything else keeps the default.
    pub fn from_settings(data: &Json) -> Self {
        let mut switched = Self {
            order: ColumnOrder::from_settings(data),
            ..Self::default()
        };
        if let Some(names) = data.get("columns").and_then(Json::as_array) {
            switched.shown = Column::ALL
                .map(|column| names.iter().any(|name| name.as_str() == Some(column.key())));
        }
        switched
    }

    pub fn with(mut self, column: Column, on: bool) -> Self {
        self.shown[column.slot()] = on;
        self
    }

    pub fn on(self, column: Column) -> bool {
        self.shown[column.slot()]
    }

    pub fn order(self) -> ColumnOrder {
        self.order
    }

    /// Columns.dualSet: a Dual pane never draws Mode, Created or Kind, whatever the List shows.
    pub fn for_dual(self, dual: bool) -> Self {
        if dual {
            self.with(Column::Mode, false)
                .with(Column::Created, false)
                .with(Column::Kind, false)
        } else {
            self
        }
    }
}
