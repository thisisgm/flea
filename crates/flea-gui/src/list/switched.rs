//! ui.json "columns" and "columnOrder": which optional columns a list shows, and left to right in what order.
use super::Column;
use flea::jsondoc::Json;
use flea::ui_logic_settings_pages::pages::column_order;

/// The columns the user switched on, ui.json "columns"; a fresh install shows the name, size and date.
/// They draw left to right in ui.json "columnOrder"'s order, which is ALL's until a column is moved in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switched {
    shown: [bool; 4],
    order: [Column; 4],
}

impl Default for Switched {
    fn default() -> Self {
        Self {
            shown: [false, true, true, false],
            order: Column::ALL,
        }
    }
}

impl Switched {
    /// ViewState.columns: an array names what is shown, and anything else keeps the default.
    pub fn from_settings(data: &Json) -> Self {
        let keys = column_order(data);
        let mut order = Column::ALL;
        order.sort_by_key(|column| keys.iter().position(|key| *key == column.key()));
        let Some(names) = data.get("columns").and_then(Json::as_array) else {
            return Self {
                order,
                ..Self::default()
            };
        };
        let mut shown = [false; 4];
        for column in names
            .iter()
            .filter_map(Json::as_str)
            .filter_map(Column::from_key)
        {
            shown[column.slot()] = true;
        }
        Self { shown, order }
    }

    pub fn with(mut self, column: Column, on: bool) -> Self {
        self.shown[column.slot()] = on;
        self
    }

    pub fn on(self, column: Column) -> bool {
        self.shown[column.slot()]
    }

    /// Left to right, the order the columns draw in.
    pub fn order(self) -> [Column; 4] {
        self.order
    }

    /// Columns.dualSet: a Dual pane never draws Mode or Kind, whatever the List shows.
    pub fn for_dual(self, dual: bool) -> Self {
        if dual {
            self.with(Column::Mode, false).with(Column::Kind, false)
        } else {
            self
        }
    }
}
