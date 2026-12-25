use super::geometry::Slot;
use super::paint::{Palette, HOVER, WASH};
use gpui::Hsla;
use std::rc::Rc;

/// True only when an active fuzzy jump matches `index` in the active column.
pub(crate) fn jump_hit(slot: Slot, jump_matches: Option<&[usize]>, index: usize) -> bool {
    slot == Slot::Active && jump_matches.is_some_and(|rows| rows.binary_search(&index).is_ok())
}

/// The focus and selection the active track paints, G1.05's read-only snapshot; peek tracks read only the hover.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Focus {
    pub drop: Option<(Slot, usize, gpui::SharedString)>,
    pub cursor: Option<usize>,
    /// A pane without the keyboard keeps its quiet cursor.
    pub grey: bool,
    pub focus_blocked: bool,
    /// Marked listing indices, sorted.
    pub selected: Rc<[usize]>,
    pub hover: Option<(Slot, usize)>,
    /// Settings > View > Highlight on hover: the pointer's row washes and brightens; hover stays the pointer's.
    pub hover_wash: bool,
    /// The row a rename edits, and the band's Grow on the track hosting it.
    pub renaming: Option<usize>,
    pub rename_slot: Option<Slot>,
    pub menu_target: Option<(Slot, usize)>,
    pub grow: crate::list::pane::Grow,
}

impl Focus {
    pub fn grow_for(&self, slot: Slot) -> crate::list::pane::Grow {
        if slot == self.rename_slot.unwrap_or(Slot::Active) {
            self.grow
        } else {
            Default::default()
        }
    }

    /// The pointer's row as drawn: lit only while Highlight on hover is ticked.
    pub(super) fn hover_lit(&self, slot: Slot, index: usize) -> bool {
        self.hover_wash && self.hover == Some((slot, index))
    }

    pub(super) fn dropping(&self, slot: Slot, index: usize) -> bool {
        self.drop
            .as_ref()
            .is_some_and(|(target_slot, row, _)| *target_slot == slot && *row == index)
    }
    pub(crate) fn marked(&self, slot: Slot, index: usize) -> bool {
        slot == Slot::Active && self.selected.binary_search(&index).is_ok()
    }

    /// Selection supplies the plate even when the cursor or drop edge is present.
    pub fn plate(&self, palette: &Palette, slot: Slot, index: usize, lifted: bool) -> Option<Hsla> {
        let cursor = slot == Slot::Active && self.cursor == Some(index);
        if self.marked(slot, index) {
            Some(palette.selection.fill)
        } else if self.dropping(slot, index) {
            Some(palette.accent.opacity(WASH))
        } else if cursor {
            Some(crate::controls::cursor_wash(
                palette.foreground,
                self.strong(),
            ))
        } else if lifted || self.hover_lit(slot, index) {
            Some(palette.foreground.opacity(HOVER))
        } else {
            None
        }
    }

    /// Row ground including the fuzzy jump accent wash when no stronger plate claims the row.
    pub(crate) fn plate_or_jump(
        &self,
        palette: &Palette,
        slot: Slot,
        index: usize,
        lifted: bool,
        jump_matches: Option<&[usize]>,
    ) -> Option<Hsla> {
        self.plate(palette, slot, index, lifted).or_else(|| {
            jump_hit(slot, jump_matches, index)
                .then(|| palette.accent.opacity(crate::list::JUMP_ROW_WASH))
        })
    }

    /// The active pane owns the cursor unless an editor is holding its keys.
    pub(super) fn strong(&self) -> bool {
        !self.grey && self.renaming.is_none()
    }

    /// Drop targets and inline editors take precedence over the cursor edge.
    pub(super) fn cursor_edge(&self, slot: Slot, index: usize) -> bool {
        !self.focus_blocked
            && slot == Slot::Active
            && self.cursor == Some(index)
            && self.renaming != Some(index)
            && self.drop.is_none()
    }
}
