use super::*;

impl Shell {
    pub(super) fn filter_step(&mut self, side: usize, action: &str, cx: &mut Context<Self>) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let before = (host.pane.cursor, host.pane.scroll_y, host.input.hovered);
        let vertical = input::vertical_step(
            host,
            self.view == crate::window::startup::View::Grid,
            action == "cursorDown",
        );
        let page = (host.pane.visible_rows() / 2).max(1) as isize;
        let mut pane = Seam {
            pane: &mut host.pane,
            selected: &mut host.selected,
        };
        let filter = &host.filter.owner;
        match action {
            "cursorDown" | "cursorUp" => filter.step(vertical, &mut pane),
            "pageDown" => filter.step(page, &mut pane),
            "pageUp" => filter.step(-page, &mut pane),
            "cursorFirst" => filter.set_cursor_view(0, &mut pane),
            _ => filter.set_cursor_view(isize::MAX, &mut pane),
        }
        let mark = host.selected.first().copied();
        host.input
            .selection
            .follow(&mut host.selected, host.pane.cursor);
        host.input.keyboard();
        if before != (host.pane.cursor, host.pane.scroll_y, host.input.hovered)
            || mark != host.selected.first().copied()
        {
            cx.notify();
        }
    }
}
