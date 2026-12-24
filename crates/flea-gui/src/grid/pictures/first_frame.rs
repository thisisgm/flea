//! What a pane's pictures learn when its window presents Frame 1.
use super::{Key, Pictures};

impl Pictures {
    /// A pane opened after Frame 1 has no first frame of its own to protect.
    pub(crate) fn start_presented(&self, presented: bool) {
        self.map.borrow_mut().first_frame_presented = presented;
    }

    /// Notes Frame 1, answering the plan that was still waiting for it.
    pub(super) fn presented(&self) -> Option<Key> {
        let mut map = self.map.borrow_mut();
        map.first_frame_presented = true;
        (!map.settled && map.settle.is_some())
            .then_some(map.key)
            .flatten()
    }
}
