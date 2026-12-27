//! The footer follows the producer currently covering the pane.
use crate::state::Shell;
use gpui::Context;

impl Shell {
    pub(crate) fn sync_footer_owner(&mut self, cx: &mut Context<Self>) {
        let external_line = self
            .trash
            .as_ref()
            .filter(|host| host.side == self.focus_side && self.slots.covers[host.side].is_some())
            .map(|host| host.messages.clone());
        let catalog = self.locale.catalog.clone();
        self.footer(cx).update(cx, |footer, cx| {
            if footer.external_line.as_ref().map(|line| line.entity_id())
                != external_line.as_ref().map(|line| line.entity_id())
            {
                let previous = footer.message_line();
                previous.update(cx, |line, cx| line.follow_jobs(None, cx));
                if let Some(line) = &external_line {
                    line.update(cx, |line, cx| line.translated(catalog, cx));
                }
                footer.external_line = external_line;
                cx.notify();
            }
            footer.message_line().update(cx, |line, cx| {
                line.follow_jobs(self.overlay.as_ref(), cx);
            });
        });
    }
}

pub(super) fn list_element(
    side: usize,
    host: &crate::window::pane::PaneHost,
    rows: crate::list::RowStates,
    window: &gpui::Window,
    cx: &gpui::Context<crate::state::Shell>,
) -> crate::list::ListElement {
    crate::list::ListElement::with_states(
        std::rc::Rc::clone(&host.pane.held),
        host.input.drawn(host.pane.scroll_y),
        rows,
        std::rc::Rc::clone(&host.list),
    )
    .with_accessibility(
        crate::accessibility::PaneOwner::new(side, cx),
        window.is_a11y_active().then(|| host.pane.path()),
    )
    .with_icon_path(host.icon_base())
    .with_filter(host.filter.shown.clone())
    .with_jump_matches(host.jump.matches(host.pane.held.listing))
}
