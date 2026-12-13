//! Read original bytes only when touched, off the UI thread and within the preview's storage gate.
use super::{selection::document_lines, CodeView};
use crate::{g2::doc_preview::selection::Position, window::preview_text_selection::PreviewFooter};
use flea::ui_logic_doc_preview::code_view::{Ask, Reply, Source, LINE_CAP};
use gpui::{AppContext, Context, Task, Window};
use std::io::Read;

#[derive(Default)]
pub(super) struct SelectionSource {
    pub(super) footer: PreviewFooter,
    pub(super) copy_changed: bool,
    read: Option<Task<()>>,
    pub(super) fetch: Option<Fetch>,
}

#[derive(Clone, Copy)]
pub(super) struct Fetch {
    pub(super) token: u64,
    first_missing: usize,
    range_start: usize,
}

pub(in crate::g2::doc_preview) fn read(path: &str, limit: u64) -> Option<String> {
    let file = flea::backend::regfile::open_regular(&flea::bytename::view(path))?;
    if file.metadata().ok()?.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    // The same characters the backend drew, so a Latin-1 or UTF-16 file copies what it shows.
    let text = flea::textdecode::decode(&bytes).into_owned();
    (!text.contains('\0')).then_some(text)
}

impl CodeView {
    fn start_selection_read(&mut self, cx: &mut Context<Self>) {
        let path = self.lines.path.clone();
        let limit = self.max_bytes;
        let read = cx.background_spawn(async move { read(&path, limit) });
        self.selection.set_pending(true);
        self.selection_source.read = Some(cx.spawn(async move |this, cx| {
            let text = read.await;
            let _ = this.update(cx, |view, cx| {
                view.selection_source.read = None;
                view.finish_selection_read(text, cx);
                cx.notify();
            });
        }));
    }

    fn finish_selection_read(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        let Some(range) = self.selection.range() else {
            return;
        };
        let Some(text) = text else {
            self.fetch_selection(0, cx);
            return;
        };
        let whole = range.start == Position::default() && range.end.byte == usize::MAX;
        let rows: Vec<_> = text.split_inclusive('\n').collect();
        let exact = !self.lines.rev_changed
            && rows.len() == self.lines.total
            && self.same_selection_source(&rows);
        let append = !self.lines.rev_changed
            && !whole
            && rows.len() > self.lines.total
            && self.same_selection_source(&rows);
        if exact || append || (whole && !text.is_empty()) {
            let lines = document_lines(&text);
            if whole && !exact {
                self.selection.extend_all(Position {
                    chunk: lines.len() - 1,
                    byte: usize::MAX,
                });
            }
            self.selection.chunks.clear();
            self.selection.lines = Some(lines);
        } else if whole
            || self.lines.rev_changed
            || !(range.start.chunk..=range.end.chunk).all(|id| self.hold_selection_row(id))
        {
            self.block_changed(cx);
            return;
        }
        self.selection.set_pending(false);
        self.selection.complete_copy(cx);
    }

    pub(super) fn reset_selection_source(&mut self, cx: &mut Context<Self>) {
        self.clear_copy_changed(cx);
        self.selection.unblock_copy();
        self.selection.set_pending(false);
        self.selection_source.read = None;
        self.selection_source.fetch = None;
        self.selection.lines = None;
        self.selection.chunks.clear();
    }

    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.reset_selection_source(cx);
        self.selection.clear_range();
        cx.notify();
    }

    pub(super) fn arm_selection(&self, window: &Window, cx: &mut Context<Self>) {
        self.selection.arm(window, cx, Self::select_all_text);
        self.selection
            .arm_actions(window, cx, Self::clear_selection, Self::repeat_copy_changed);
    }

    fn block_changed(&mut self, cx: &mut Context<Self>) {
        self.selection.block_copy();
        self.selection_source.copy_changed = true;
        self.repeat_copy_changed(cx);
        cx.notify();
    }

    fn clear_copy_changed(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.selection_source.copy_changed) {
            self.selection_source.footer.clear_owned(cx);
        }
    }

    fn repeat_copy_changed(&mut self, cx: &mut Context<Self>) {
        if self.selection_source.copy_changed {
            self.selection_source
                .footer
                .say_owned(|catalog| catalog.tr("document.csv_copy_changed"), cx);
        }
    }

    pub(crate) fn owns_reply(&self, token: u64) -> bool {
        self.lines.token == token
            || self
                .selection_source
                .fetch
                .is_some_and(|fetch| fetch.token == token)
    }

    pub(super) fn formatted_selection(&self) -> bool {
        self.lines.answer == flea::ui_logic_doc_preview::code_view::Answer::Formatted
    }

    pub(super) fn settle_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.range().is_none()
            || self.selection_source.read.is_some()
            || self.selection_source.fetch.is_some()
            || self.selection_source.copy_changed
        {
            return;
        }
        if self.selection.lines.is_none() && !self.lines.from_text && !self.formatted_selection() {
            self.start_selection_read(cx);
        } else {
            self.fetch_selection(0, cx);
        }
    }

    fn fetch_selection(&mut self, from: usize, cx: &mut Context<Self>) {
        if self.lines.rev_changed {
            self.block_changed(cx);
            return;
        }
        self.selection.set_pending(false);
        if self.selection.lines.is_none() {
            if let Some(range) = self.selection.range() {
                if let Some(missing) = (range.start.chunk.max(from)..=range.end.chunk)
                    .find(|id| !self.hold_selection_row(*id))
                {
                    let ask = Ask {
                        source: match self.lines.text.as_ref().filter(|_| self.lines.from_text) {
                            Some(text) => Source::Text {
                                text: text.clone(),
                                name: self.lines.path.rsplit('/').next().unwrap_or("").to_owned(),
                            },
                            None => Source::Path(self.lines.path.clone()),
                        },
                        first: missing + 1,
                        count: (range.end.chunk - missing + 1).min(LINE_CAP),
                    };
                    let Some(host) = &self.host else { return };
                    let token = host.ask_code(&format!("{}:selection", self.slot), &ask);
                    self.selection_source.fetch = Some(Fetch {
                        token,
                        first_missing: missing,
                        range_start: range.start.chunk,
                    });
                    self.selection.set_pending(true);
                    return;
                }
            }
        }
        self.selection.complete_copy(cx);
    }

    pub(super) fn selection_answered(&mut self, reply: Reply, cx: &mut Context<Self>) {
        let Some(fetch) = self.selection_source.fetch.take() else {
            return;
        };
        let expected = fetch.first_missing;
        if reply.total != self.lines.total || self.lines.rev != reply.rev || self.lines.rev_changed
        {
            self.block_changed(cx);
            return;
        }
        if reply.first != expected + 1
            || !reply.state.settled()
            || (reply.state == flea::ui_logic_doc_preview::code_view::Answer::Formatted)
                != self.formatted_selection()
            || reply.lines.is_empty()
        {
            self.selection.set_pending(false);
            self.selection.complete_copy(cx);
            return;
        }
        let rows: Vec<String> = reply.lines.into_iter().map(flatten).collect();
        if (expected..)
            .zip(&rows)
            .any(|(id, text)| !self.matches_held_row(id, text))
        {
            self.block_changed(cx);
            return;
        }
        let count = rows.len();
        for (id, mut text) in (expected..).zip(rows) {
            if id + 1 < reply.total || self.formatted_selection() {
                text.push('\n');
            }
            self.selection.chunk_text(id, text);
        }
        let widened = self
            .selection
            .range()
            .is_some_and(|range| range.start.chunk < fetch.range_start);
        let from = if widened { 0 } else { expected + count };
        self.fetch_selection(from, cx);
    }

    fn matches_held_row(&self, id: usize, text: &str) -> bool {
        self.lines
            .row(id + 1)
            .is_none_or(|runs| row_text(runs) == text)
            && self
                .selection
                .chunks
                .get(&id)
                .is_none_or(|chunk| chunk.raw.strip_suffix('\n').unwrap_or(&chunk.raw) == text)
    }

    pub(super) fn same_selection_source(&self, rows: &[&str]) -> bool {
        let row = |id: usize| {
            let raw = rows.get(id)?;
            let text = raw.strip_suffix('\n').unwrap_or(raw);
            Some(text.strip_suffix('\r').unwrap_or(text))
        };
        self.lines
            .held_rows()
            .all(|(line, runs)| row(line - 1).is_some_and(|text| row_text(runs) == text))
            && self
                .selection
                .chunks
                .keys()
                .all(|&id| row(id).is_some_and(|text| self.matches_held_row(id, text)))
    }
}

fn row_text(runs: &flea::ui_logic_doc_preview::code_view::Runs) -> String {
    runs.iter().map(|(_, text)| text.as_str()).collect()
}

fn flatten(runs: flea::ui_logic_doc_preview::code_view::Runs) -> String {
    runs.into_iter().map(|(_, text)| text).collect()
}

#[test]
fn gm_prevsel_original_read_is_bounded_and_rejects_nonregular_files() {
    assert!(read("/dev/null", 65536).is_none());
    assert!(read("/proc/self/status", 1).is_none());
    assert!(read("/proc/self/status", 65536)
        .unwrap()
        .starts_with("Name:"));
}

#[cfg(test)]
#[path = "selection_source_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "selection_source_rev_tests.rs"]
mod rev_tests;
