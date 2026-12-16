//! A card that esc closes covers the strip: what esc would acknowledge leaves when the card opens, and nothing that names esc draws under it.
use super::Messages;
use crate::ui_logic_status_feedback::status::{transient_of, Hint, Shown};

impl Messages {
    /// Covers or uncovers the strip; only an edge changes anything.
    pub fn cover(&mut self, covered: bool, now: u64) {
        if covered == self.covered {
            return;
        }
        self.covered = covered;
        if covered {
            // The card's esc takes the key the strip named, so opening it answers that strip, as esc would.
            self.errors.clear();
            if self.notice_hint == Hint::Dismiss {
                self.clear_notice();
            }
        }
        // Whatever was said under the card waits unclocked, then gets its whole time once it shows.
        self.error_drawn = None;
        self.sync_notice_timer(now);
    }

    pub fn covered(&self) -> bool {
        self.covered
    }

    /// Under the card errors and a notice that names esc wait; any other notice or a prompt still draws.
    pub(super) fn shown_under_card(&self) -> Shown {
        let notice = if self.notice_hint == Hint::Dismiss {
            ""
        } else {
            self.notice.as_str()
        };
        transient_of(&[], notice, &self.prompt, self.arm_live())
    }
}
