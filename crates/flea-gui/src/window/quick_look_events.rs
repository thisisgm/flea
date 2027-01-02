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
                    cx.write_clipboard(
                        gpui::ClipboardKind::Standard,
                        ClipboardItem::new_string(host.patch.clone()),
                    );
                }
            }
            Event::PluginPage(step) => self.quick_look_turn_plugin_page(step, window, cx),
            Event::PictureReady => self.prefetch_quick_look(window, cx),
            Event::OpenWith => self.quick_look_open_with(cx),
            // Follow runs at dispatch; a queued close cannot retire a reopened subject.
            Event::Follow(_) | Event::Closed => {}
        }
    }

    /// Opens or replaces the card's subject and sends its one ask; the card takes the keyboard.
    pub(super) fn show(
        &mut self,
        subject: Subject,
        revealed: bool,
        line: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_with_plugin_page(subject, revealed, line, None, window, cx);
    }

    pub(in crate::window::quick_look) fn show_with_plugin_page(
        &mut self,
        subject: Subject,
        revealed: bool,
        line: Option<String>,
        page: Option<crate::g2::quick_look_overlay::PluginPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start_expanded = open_expanded(&self.launch.settings.data);
        let Some(host) = self.quick_look.as_mut() else {
            return;
        };
        let opening = !host.view.read(cx).is_open();
        if opening {
            self.user_keys.goto.cancel();
            host.follow = Default::default();
            host.prior = self.keyboard.context;
            for pane in self.panes.iter_mut().flatten() {
                pane.cancel_pending_input();
            }
        }
        let side = host.side;
        let row = host
            .row
            .and_then(|i| self.panes[side].as_ref()?.pane.held.row(i));
        let context = if page.as_ref().is_some_and(|page| page.has_pager()) {
            Keys::Preview
        } else {
            keys::context(&subject)
        };
        host.view.update(cx, |view, cx| {
            if opening {
                view.expanded = start_expanded;
            }
            view.set_info_facts(row.filter(|row| row.name == subject.name).map(Into::into));
            if page.is_some() {
                view.open_with_plugin_page(subject, revealed, page, cx);
            } else {
                view.open(subject, revealed, cx);
            }
        });
        host.open = true;
        self.keyboard.context = context;
        self.keyboard.disarm();
        window.focus(&self.focus, cx);
        if let Some(line) = line {
            self.quick_look_send(side, line);
        }
        cx.notify();
    }

    /// The card's Open With opens the row menu's chooser for the file the card shows.
    fn quick_look_open_with(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.quick_look.as_ref() else {
            return;
        };
        let (side, view) = (host.side, host.view.clone());
        let Some(subject) = view.read(cx).subject() else {
            return;
        };
        let Some(pane) = self.panes[side].as_ref() else {
            return;
        };
        // A failed neighbour preview must never select a same-named file in this pane.
        let path = match subject.body.doc() {
            Some(doc) if host.row.is_none() => doc.path.clone(),
            _ => crate::navigation::history::join(pane.pane.path(), &subject.name),
        };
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
        let shown = &pane.input.shown;
        let grid = if self.view == crate::window::startup::View::Grid {
            let Some(grid) = pane
                .grid
                .as_ref()
                .filter(|grid| grid.view.visible && !grid.view.hidden_held)
            else {
                return;
            };
            let drawn = grid.state.borrow();
            if drawn
                .frame_held
                .as_ref()
                .is_none_or(|frame| !std::rc::Rc::ptr_eq(frame, &pane.pane.held))
            {
                return;
            }
            Some(drawn)
        } else {
            None
        };
        let (current, stride) = if let Some(frame) = &grid {
            let Some(tile) = frame.drawn().iter().find(|tile| tile.listing == cursor) else {
                return;
            };
            let Some(layout) = frame.layout.as_ref() else {
                return;
            };
            (tile.view, layout.columns)
        } else {
            let Some(current) = shown.view_of(cursor) else {
                return;
            };
            (current, 1)
        };
        let direction = host.follow.last.map_or(1, |(_, step)| step.signum()) as isize;
        let paths = adjacent(current, stride, direction)
            .filter_map(|index| {
                let row = if let Some(frame) = &grid {
                    frame
                        .drawn()
                        .iter()
                        .find(|tile| tile.view == index)?
                        .listing
                } else {
                    shown
                        .as_ref()
                        .map_or(Some(index), |rows| rows.get(index).copied())?
                };
                pane.pane.held.row(row)
            })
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

fn adjacent(current: usize, stride: usize, direction: isize) -> impl Iterator<Item = usize> {
    let vertical = direction * stride as isize;
    [direction, vertical, -direction, -vertical]
        .into_iter()
        .enumerate()
        .filter(move |(position, _)| stride != 1 || position % 2 == 0)
        .filter_map(move |(_, step)| current.checked_add_signed(step))
}

#[cfg(test)]
#[test]
fn adjacent_prefetch_uses_the_grid_stride_and_travel_direction() {
    assert_eq!(adjacent(20, 4, 1).collect::<Vec<_>>(), [21, 24, 19, 16]);
    assert_eq!(adjacent(20, 4, -1).collect::<Vec<_>>(), [19, 16, 21, 24]);
    assert_eq!(adjacent(0, 1, -1).collect::<Vec<_>>(), [1]);
}

#[cfg(test)]
#[path = "quick_look_prefetch_tests.rs"]
mod tests;
