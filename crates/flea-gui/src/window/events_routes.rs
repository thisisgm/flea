//! Route non-listing replies before the pane consumes a listing message.
use crate::{backend::Event, state::Shell};
use flea::jsondoc::{self, Json};
use gpui::{Context, Window};

const OPENER_TYPES: &[&str] = &[r#""linktarget""#, r#""unmounted""#, r#""gone""#];

fn accepts_line(line: &str) -> bool {
    OPENER_TYPES.iter().any(|kind| line.contains(kind))
}

impl Shell {
    /// A line no earlier surface took. The open menu hears it last, unless its own reply was read here.
    pub(super) fn receive_producer(
        &mut self,
        side: usize,
        line: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> super::effect::Effect {
        if let Some(refreshed) = self.archive_formats_line(side, &line, window, cx) {
            return if refreshed {
                super::effect::Effect::Frame
            } else {
                super::effect::Effect::Sheet
            };
        }
        self.slow_line(&line, cx);
        if self.open_with_line(side, &line, cx) || self.fileops_line(side, &line, window, cx) {
            return super::effect::Effect::Frame;
        }
        let menu_taken = self.menu_reply(side, &line, window, cx);
        if let Some(parsed) = flea::ui_logic_file_ops::parse(&line) {
            self.operation_line(side, &line, window, cx);
            if let flea::ui_logic_file_ops::Event::TransferDone(done) = parsed {
                self.transfer_refresh(side, window, cx);
                self.retry_failed(side, &done.retry_paths, window, cx);
            }
        }
        if !menu_taken {
            cx.emit(crate::g2::context_menus::join::ProducerReply { side, line });
        }
        super::effect::Effect::Frame
    }

    pub(super) fn route_surface_event(
        &mut self,
        side: usize,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<super::effect::Effect> {
        if self.opener_wire(side, event, window, cx)
            || self.quick_look_line(side, event, window, cx)
            || self.selection_preview_event(side, event, window, cx)
            || self.grid_pictures_event(side, event, window, cx)
            || self.provider_event(side, event, window, cx)
        {
            return Some(super::effect::Effect::Frame);
        }
        if let Some(visual) = self.clipboard_receive(side, event, window, cx) {
            return Some(if visual {
                super::effect::Effect::Frame
            } else {
                super::effect::Effect::Sheet
            });
        }
        self.nearby_event(side, event, window, cx)
            .then_some(super::effect::Effect::Frame)
    }

    // A Trash line goes to the operation view first when one is open, then to the Trash pane.
    pub(super) fn trash_event(
        &mut self,
        side: usize,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Event::TrashLine(line) = event else {
            return false;
        };
        if self.operation_view(side).is_some() {
            self.operation_line(side, line, window, cx);
        }
        self.trash_line(side, line, cx);
        true
    }

    fn opener_wire(
        &mut self,
        side: usize,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Event::Producer(line) = event else {
            return false;
        };
        if !accepts_line(line) {
            return false;
        }
        let Ok(doc) = jsondoc::parse(line) else {
            return false;
        };
        match doc.get("t").and_then(Json::as_str) {
            Some("linktarget") => self.original_reply(side, &doc, window, cx),
            Some("unmounted") => {
                self.left_folder(side, &doc, "dialogs.file.disconnected", window, cx)
            }
            Some("gone") => self.left_folder(side, &doc, "tabs.folder_gone", window, cx),
            _ => return false,
        }
        true
    }

    // The open folder's volume went, or the folder or one above it was deleted or moved: the pane and every hidden tab inside it land on the nearest folder still there.
    fn left_folder(
        &mut self,
        side: usize,
        doc: &Json,
        said: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = |key| doc.get(key).and_then(Json::as_str);
        let (Some(path), Some(parent)) = (text("path"), text("parent")) else {
            return;
        };
        if !path.starts_with('/') || !parent.starts_with('/') || parent.is_empty() {
            return;
        }
        let root = crate::tabs::gone::vanished_root(path, parent);
        if let Some(root) = &root {
            let mut moved = false;
            for tabs in &mut self.strip.tabs {
                moved |= tabs.land_gone(root, parent);
            }
            if moved {
                cx.notify();
            }
        }
        // A list still out inside the folder that went, an ancestor of path included, would fail too, so it gives way to parent.
        let scope = root.as_deref().unwrap_or(path);
        let affected = self.panes[side].as_ref().is_some_and(|host| {
            let place = host.pane.place();
            place == scope
                || place
                    .strip_prefix(scope)
                    .is_some_and(|tail| tail.starts_with('/'))
        });
        if !affected {
            return;
        }
        self.search_leave_async(side, window, cx);
        if self
            .menu
            .captured
            .as_ref()
            .is_some_and(|capture| capture.side == side)
        {
            self.retire_menu(window, cx);
        }
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        host.nav.pending_select = None;
        let options = crate::pane::swap::Options {
            supersede: true,
            ..Default::default()
        };
        let _ = host
            .nav
            .open_without_history(&mut host.pane, parent, options, None, false);
        self.run_navigation(side, window, cx);
        let said = self.locale.catalog.tr(said);
        self.opener_say(side, said, false, cx);
    }
}

#[cfg(test)]
mod wire_guard_tests {
    use super::accepts_line;

    #[test]
    fn perf_list_grid_opener_guard_accepts_handled_frames() {
        assert!(accepts_line(r#"{"t":"linktarget"}"#));
        assert!(accepts_line(r#"{"t":"unmounted"}"#));
        assert!(accepts_line(r#"{"t":"gone"}"#));
        for line in [r#"{"t":"thumbed"}"#, r#"{"t":"fsinfo"}"#, r#"{"t":"rows"}"#] {
            assert!(!accepts_line(line), "{line}");
        }
    }
}
