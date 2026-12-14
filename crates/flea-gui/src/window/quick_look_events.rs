//! Quick Look events and the host's adjacent rows.
use super::*;
use gpui::ClipboardItem;

impl Shell {
    pub(super) fn quick_look_event(
        &mut self,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            Event::Closed if !self.quick_look_open(cx) => self.quick_look_closed(window, cx),
            // CompareView copyPatch: the whole patch, headers included, goes to the clipboard.
            Event::CopyPatch => {
                if let Some(host) = self.quick_look.as_ref().filter(|h| !h.patch.is_empty()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(host.patch.clone()));
                }
            }
            Event::PictureReady => self.prefetch_quick_look(window, cx),
            Event::OpenWith => self.quick_look_open_with(cx),
            // Follow runs at dispatch; a queued close cannot retire a reopened subject.
            Event::Follow(_) | Event::Closed => {}
        }
    }

    /// The card's Open With opens the row menu's chooser for the file the card shows.
    fn quick_look_open_with(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.quick_look.as_ref() else {
            return;
        };
        let (side, view) = (host.side, host.view.clone());
        let Some(name) = view.read(cx).subject().map(|s| s.name.clone()) else {
            return;
        };
        let Some(pane) = self.panes[side].as_ref() else {
            return;
        };
        let path = crate::navigation::history::join(pane.pane.path(), &name);
        self.open_open_with(side, path, cx);
    }

    fn prefetch_quick_look(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = &self.quick_look else {
            return;
        };
        let Some(pane) = self.panes[host.side]
            .as_ref()
            .filter(|p| !p.pane.busy() && !p.stopped)
        else {
            return;
        };
        let cursor = pane.pane.cursor;
        if host.row != Some(cursor) {
            return;
        }
        let paths = [cursor.checked_add(1), cursor.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|index| pane.pane.held.row(index))
            .filter(|row| {
                !row.dir
                    && row.link.is_none()
                    && crate::g2::quick_look_overlay::prefetch_name(&row.name)
                    && kinds::quick_look_kind(&row.icon, &row.name, false) == State::Image
            })
            .map(|row| {
                flea::bytename::exact(crate::navigation::history::join(
                    pane.pane.path(),
                    &row.name,
                ))
            })
            .collect();
        host.view.update(cx, |view, cx| {
            view.prefetch(
                paths,
                window.viewport_size(),
                window.scale_factor().into(),
                cx,
            );
        });
    }
}
