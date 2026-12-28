//! Which list columns a pane of a given width draws and where, after ui/js/Columns.js: oversized stored widths shrink before a switched-on column drops.
use flea::jsondoc::Json;

#[path = "switched.rs"]
mod switched;
pub use switched::{ColumnOrder, Switched};

/// The five optional columns; the name is the one column that never drops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    Mode,
    Size,
    Date,
    Created,
    Kind,
}

impl Column {
    /// Left to right as shipped, until "columnOrder" says otherwise; also every per-column array's order.
    pub const ALL: [Column; 5] = [
        Column::Mode,
        Column::Size,
        Column::Date,
        Column::Created,
        Column::Kind,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Column::Mode => "mode",
            Column::Size => "size",
            Column::Date => "date",
            Column::Created => "created",
            Column::Kind => "kind",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.key() == key)
    }

    /// The column's place in ALL, which every per-column array uses.
    pub fn slot(self) -> usize {
        self as usize
    }

    /// Mode sets its text on the cell's left edge, every other column on its right.
    pub fn right_aligned(self) -> bool {
        self != Column::Mode
    }
}

/// The rails a dragged or fitted edge clamps to, src/uischema.rs's column width rule.
pub const MIN_WIDTH: u32 = 48;
pub const MAX_WIDTH: u32 = 480;

/// Columns.clampListWidth(): one whole pixel inside the rails, whatever was handed in.
pub fn clamp_width(px: f64) -> u32 {
    let n = px.round();
    if n.is_nan() || n < f64::from(MIN_WIDTH) {
        MIN_WIDTH
    } else {
        n.min(f64::from(MAX_WIDTH)) as u32
    }
}

/// Columns.autofitWidth(): the widest held cell, clamped; an empty window keeps the width it has.
pub fn autofit_width(widths: &[f32], fallback: f64) -> u32 {
    if widths.is_empty() {
        return clamp_width(fallback);
    }
    let best = widths
        .iter()
        .map(|width| width.round())
        .filter(|width| *width >= 0.)
        .fold(MIN_WIDTH as f32, f32::max);
    clamp_width(f64::from(best))
}

/// ui.json "columnWidths": a finite number at or above zero, rounded and clamped; any other value reads as the measured width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoredWidths([Option<u32>; 5]);

impl StoredWidths {
    pub fn from_settings(data: &Json) -> Self {
        let mut widths = [None; 5];
        if let Some(Json::Obj(pairs)) = data.get("columnWidths") {
            for column in Column::ALL {
                let stored = pairs
                    .iter()
                    .rev()
                    .find(|(key, _)| key == column.key())
                    .and_then(|(_, value)| value.as_f64());
                widths[column.slot()] = stored
                    .filter(|n| n.is_finite() && *n >= 0.)
                    .map(|n| clamp_width(n.round()));
            }
        }
        Self(widths)
    }

    pub fn get(self, column: Column) -> Option<u32> {
        self.0[column.slot()]
    }

    pub fn with(mut self, column: Column, width: u32) -> Self {
        self.0[column.slot()] = Some(clamp_width(f64::from(width)));
        self
    }
}

/// The resolved geometry Columns.js reads: padding, the mark slot, the gap, the name's floor and each column's measured width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub pad: f32,
    pub icon: f32,
    pub gap: f32,
    pub name_min: f32,
    pub measured: [f32; 5],
    /// Row.qml in Dual: Size sits flush against Modified, with no gap between them.
    pub flush_size: bool,
    /// Item-count mode default wanted width for Size; measured[Size] stays at SIZE_CHARS so shrink/drop thresholds hold.
    pub items_size: Option<f32>,
}

// Theme.qml's character counts: "rwxr-xr-x", "1000.0 kB", "2026-09-12 15:29", and the name floor of twenty.
const MODE_CHARS: f32 = 9.;
pub(crate) const SIZE_CHARS: f32 = 9.;
pub(crate) const SIZE_ITEMS_MAX_CHARS: f32 = 20.;
const DATE_CHARS: f32 = 16.;
const NAME_MIN_CHARS: f32 = 20.;
// Kind text varies too much for a character count: 120 px at the OEM's base small size of 12.
const KIND_BASE: f32 = 120.;
const KIND_BASE_SIZE: f32 = 12.;

impl Tokens {
    /// Every width from the small-body advance of "0", the unit the fixed columns are written in.
    pub fn measure(pad: f32, icon: f32, gap: f32, advance: f32, body_small: f32) -> Self {
        let chars = |count: f32| (count * advance).round();
        Self {
            pad,
            icon,
            gap,
            name_min: chars(NAME_MIN_CHARS),
            measured: [
                chars(MODE_CHARS),
                chars(SIZE_CHARS),
                chars(DATE_CHARS),
                chars(DATE_CHARS),
                (KIND_BASE * body_small / KIND_BASE_SIZE).round(),
            ],
            flush_size: false,
            items_size: None,
        }
    }

    /// Dual metadata cells abut; the mark-to-name gap remains in the leading slot.
    pub fn for_dual(mut self, dual: bool) -> Self {
        if dual {
            self.icon += self.gap;
            self.gap = 0.;
        }
        self
    }

    /// Widens only Size's default wanted width in item-count mode without moving its shrink floor.
    pub fn with_items_size(mut self, width: Option<f32>) -> Self {
        self.items_size = width.map(|w| w.max(self.measured[Column::Size.slot()]));
        self
    }

    /// The width a column wants: the stored one, else the item-count default for Size, else the measured one.
    pub fn wanted(&self, column: Column, stored: StoredWidths) -> f32 {
        stored.get(column).map_or_else(
            || {
                if column == Column::Size {
                    self.items_size.unwrap_or(self.measured[column.slot()])
                } else {
                    self.measured[column.slot()]
                }
            },
            |width| width as f32,
        )
    }

    /// The room before a column, given the drawn column to its left. Mode's text starts at its left edge, so after a
    /// column that ends its text at the right edge it takes a wider gutter, or "72 B" and "rwxr-xr-x" would run together.
    fn before(&self, left: Option<Column>, column: Column) -> f32 {
        match (left, column) {
            (Some(_), Column::Mode) => self.pad + 3. * self.gap,
            (Some(Column::Size), Column::Date) if self.flush_size => 0.,
            _ => self.gap,
        }
    }

    /// The name's slot at its floor: the padding either side, the mark and the gap after it.
    fn base(&self) -> f32 {
        2. * self.pad + self.icon + self.gap + self.name_min
    }
}

/// One drawn cell, in row coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    pub x: f32,
    pub width: f32,
}

impl Cell {
    pub fn right(self) -> f32 {
        self.x + self.width
    }
}

/// The drawn set for one row width: the name's cell and each column's, or None where it dropped or is switched off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layout {
    pub name: Cell,
    pub cells: [Option<Cell>; 5],
    /// Left to right, the order the cells were laid in.
    pub order: ColumnOrder,
    /// Recent uses the Mode geometry for the fixed Location column.
    pub recent_location: bool,
}

impl Layout {
    pub fn cell(&self, column: Column) -> Option<Cell> {
        self.cells[column.slot()]
    }

    pub fn shown(&self, column: Column) -> bool {
        self.cell(column).is_some()
    }

    /// The drawn columns left to right.
    pub fn drawn(&self) -> impl Iterator<Item = Column> + use<> {
        let cells = self.cells;
        self.order
            .columns()
            .filter(move |column| cells[column.slot()].is_some())
    }

    /// Whether Mode is drawn beside the name, where a tag or Git mark sits after it rather than before it.
    pub fn mode_leads(&self) -> bool {
        self.drawn().next() == Some(Column::Mode)
    }

    /// Takes a mark's room out of the name; Mode moves left with the name's edge only while it sits beside it.
    pub fn reserve(&mut self, width: f32) {
        let width = width.min(self.name.width);
        self.name.width -= width;
        if self.mode_leads()
            && let Some(mode) = &mut self.cells[Column::Mode.slot()]
        {
            mode.x -= width;
        }
    }

    /// Columns.names(): the drawn set left to right, "name,size,date" on a fresh install.
    pub fn names(&self) -> String {
        let mut out = String::from("name");
        for column in self.drawn() {
            out.push(',');
            out.push_str(if self.recent_location && column == Column::Mode {
                "location"
            } else {
                column.key()
            });
        }
        out
    }

    /// The name alone across the row, for a header over rows that have no other column.
    pub fn name_only(&self, tokens: &Tokens, row: f32) -> Self {
        chain(row, tokens, [false; 5], [0.; 5], self.order)
    }

    /// The same set with one column drawn at a drag's preview width, so the header follows the pointer and the rows do not.
    pub fn previewing(&self, column: Column, width: f32, tokens: &Tokens, row: f32) -> Self {
        let mut widths = [0.; 5];
        for each in Column::ALL {
            widths[each.slot()] = self.cell(each).map_or(0., |cell| cell.width);
        }
        if self.shown(column) {
            widths[column.slot()] = width;
        }
        let on = Column::ALL.map(|each| self.shown(each));
        Self {
            recent_location: self.recent_location,
            ..chain(row, tokens, on, widths, self.order)
        }
    }
}

/// Resolves the drawn set for a row `row` wide, the list less its scroll lane. Only switched-on columns take room;
/// each may shrink from its wanted width to the smaller of that and its measured width, and only when those floors and
/// the name's floor cannot all fit does a column drop, from the right end of the order. Stored widths are never rewritten.
pub fn resolve(row: f32, tokens: &Tokens, switched: Switched, stored: StoredWidths) -> Layout {
    let order = switched.order();
    let wanted = Column::ALL.map(|column| tokens.wanted(column, stored));
    let least = Column::ALL.map(|column| wanted[column.slot()].min(tokens.measured[column.slot()]));
    let mut on = Column::ALL.map(|column| switched.on(column));
    let need = |on: &[bool; 5], widths: &[f32; 5]| {
        let mut left = None;
        let mut need = tokens.base();
        for column in order.columns().filter(|column| on[column.slot()]) {
            need += widths[column.slot()] + tokens.before(left, column);
            left = Some(column);
        }
        need
    };
    for column in order.columns().rev() {
        if need(&on, &least) <= row {
            break;
        }
        on[column.slot()] = false;
    }
    let mut widths = wanted;
    let excess = (need(&on, &wanted) - row).ceil();
    if excess > 0. {
        let give = Column::ALL.map(|column| {
            if on[column.slot()] {
                wanted[column.slot()] - least[column.slot()]
            } else {
                0.
            }
        });
        let total: f32 = give.iter().sum();
        let mut left = excess.min(total);
        if total > 0. {
            for column in Column::ALL {
                let cut = (excess * give[column.slot()] / total).floor().min(left);
                widths[column.slot()] -= cut;
                left -= cut;
            }
        }
        // The pixels the proportional cut leaves go to the rightmost columns first, as a drop does.
        for column in order.columns().rev().filter(|column| on[column.slot()]) {
            let cut = left
                .min(widths[column.slot()] - least[column.slot()])
                .max(0.);
            widths[column.slot()] -= cut;
            left -= cut;
        }
    }
    chain(row, tokens, on, widths, order)
}

// Lays the chain from the right edge: each drawn column takes its width and the room before it, and the name keeps the rest.
pub(super) fn chain(
    row: f32,
    tokens: &Tokens,
    on: [bool; 5],
    widths: [f32; 5],
    order: ColumnOrder,
) -> Layout {
    let mut cells = [None; 5];
    let mut right = row - tokens.pad;
    let mut drawn = order
        .columns()
        .rev()
        .filter(|column| on[column.slot()])
        .peekable();
    while let Some(column) = drawn.next() {
        let width = widths[column.slot()];
        cells[column.slot()] = Some(Cell {
            x: right - width,
            width,
        });
        right -= width + tokens.before(drawn.peek().copied(), column);
    }
    let x = tokens.pad + tokens.icon + tokens.gap;
    Layout {
        name: Cell {
            x,
            width: (right - x).max(0.),
        },
        cells,
        order,
        recent_location: false,
    }
}

#[cfg(test)]
#[path = "column_order_tests.rs"]
mod column_order_tests;
#[cfg(test)]
#[path = "geometry_proptests.rs"]
mod geometry_proptests;
#[cfg(test)]
#[path = "items_width_tests.rs"]
mod items_width_tests;
