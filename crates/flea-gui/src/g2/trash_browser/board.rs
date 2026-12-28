//! design-hig boards trash, trash-strip-focus, trash-strip-hover, trash-menu and trash-emptying, as numbers.
use crate::list::{Metrics, Typeface};
use gpui::Pixels;

/// The column header's Original Location 210 at bodySmall 13 and Deleted 135.
pub const LOCATION_W: f32 = 210.;
pub const DELETED_W: f32 = 135.;
/// The trash-menu board opens the item's menu 3 under its row.
pub const MENU_DROP: f32 = 3.;
const BOARD_BODY: f32 = 14.;
const BOARD_BODY_SMALL: f32 = 13.;

/// The Trash view's measures at a text size, as TrashView.qml takes them from Theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Board {
    /// The strip, `.chrome`: a column header tall, row padding, the gap, caption type, a hairline under it.
    pub strip_h: f32,
    pub pad_x: f32,
    pub gap: f32,
    /// Strip actions are 23 tall at 14, with the gap as horizontal padding.
    pub button_h: f32,
    pub button_pad: f32,
    /// The column header, 30 tall at 14: Name from title_x, then Original Location and Deleted.
    pub header_h: f32,
    pub title_x: f32,
    pub slot: f32,
    pub location_w: f32,
    pub deleted_w: f32,
    /// `.trashv .row`: the list's row and mark, a two-hairline accent edge, body type.
    pub row_h: f32,
    pub glyph: f32,
    pub edge: f32,
    pub menu_drop: f32,
    pub body: Pixels,
    pub caption: Pixels,
}

impl Board {
    pub fn at(face: &Typeface) -> Self {
        Self::of(face, false)
    }

    /// Dual narrows the mark column and stands Name over the row names, as the folder beside it does.
    pub fn of(face: &Typeface, dual: bool) -> Self {
        let metrics = Metrics::for_typeface(face).for_dual(dual, face.body);
        let body = f32::from(face.body);
        let board = |value: f32| (value * body / BOARD_BODY).round();
        let inset = (f32::from(face.caption) / 4.).round().max(2.);
        Self {
            strip_h: metrics.header,
            pad_x: metrics.pad,
            gap: metrics.gap,
            button_h: metrics.header - metrics.hairline - 2. * inset,
            button_pad: metrics.gap,
            header_h: metrics.header,
            title_x: if dual { metrics.label_x() } else { metrics.pad },
            slot: metrics.slot,
            location_w: (LOCATION_W * f32::from(face.body_small) / BOARD_BODY_SMALL).round(),
            deleted_w: board(DELETED_W),
            row_h: metrics.row,
            glyph: metrics.mark,
            // TrashView.qml: the marked row's edge is two hairlines at every size.
            edge: crate::controls::EDGE,
            menu_drop: board(MENU_DROP),
            body: face.body,
            caption: face.caption,
        }
    }

    /// The strip and the header above the rows.
    pub fn top(&self) -> f32 {
        self.strip_h + self.header_h
    }
}

impl Default for Board {
    fn default() -> Self {
        Self::at(&Typeface::omarchy_default())
    }
}

/// Washes over foreground or accent: hairline 12%, pointer 8%, a press 14% (Buttons.js), the cursor 18%.
pub const HAIR: f32 = 0.12;
pub const HOVER: f32 = 0.08;
pub const PRESS: f32 = 0.14;
pub const WASH: f32 = 0.18;
