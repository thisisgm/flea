//! Menus draw their current card and retire flyouts immediately.
use super::Menu;

impl Menu {
    pub fn visible(&self) -> bool {
        self.opened()
    }

    pub(super) fn retire_flyout(&mut self) {
        self.flyout = None;
    }
}
