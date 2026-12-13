//! Read original bytes only when touched, off the UI thread and within the preview's storage gate.
use super::CodeView;
use flea::ui_logic_doc_preview::code_view::{Ask, Reply, Source, LINE_CAP};
use gpui::{AppContext, Context};
use std::io::Read;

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
    pub(super) fn start_selection_read(&mut self, cx: &mut Context<Self>) {
        if self.lines.from_text
            || self.selection_original.is_some()
            || self.selection_read.is_some()
        {
            return;
        }
        let path = self.lines.path.clone();
        let limit = self.max_bytes;
        let read = cx.background_spawn(async move { read(&path, limit) });
        self.selection_read = Some(cx.spawn(async move |this, cx| {
            let text = read.await;
            let _ = this.update(cx, |view, cx| {
                let text = text
                    .filter(|text| !view.formatted_selection() && view.same_selection_source(text));
                if text.is_some() {
                    view.selection.chunks.clear();
                }
                view.selection_original =
                    Some(text.as_deref().map(super::selection::document_lines));
                if view.formatted_selection() {
                    if let Some(last) = view.lines.shown().checked_sub(1) {
                        if let Some(chunk) = view.selection.chunks.get_mut(&last) {
                            chunk.append_newline();
                        }
                    }
                }
                view.selection_read = None;
                view.selection_chunks();
                view.settle_selection(cx);
                cx.notify();
            });
        }));
    }

    pub(crate) fn owns_reply(&self, token: u64) -> bool {
        self.lines.token == token
            || self
                .selection_fetch
                .is_some_and(|fetch| fetch.token == token)
    }

    pub(super) fn formatted_selection(&self) -> bool {
        self.lines.answer == flea::ui_logic_doc_preview::code_view::Answer::Formatted
    }

    pub(super) fn settle_selection(&mut self, cx: &mut Context<Self>) {
        self.selection
            .set_pending(self.selection_read.is_some() || self.selection_fetch.is_some());
        if self.selection.waiting()
            && (self.selection_read.is_some() || self.selection_fetch.is_some())
        {
            return;
        }
        self.fetch_selection(0, cx);
    }

    fn fetch_selection(&mut self, from: usize, cx: &mut Context<Self>) {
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
                    self.selection_fetch = Some(Fetch {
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
        let Some(fetch) = self.selection_fetch.take() else {
            return;
        };
        let expected = fetch.first_missing;
        if reply.first != expected + 1
            || reply.total != self.lines.total
            || !reply.state.settled()
            || (reply.state == flea::ui_logic_doc_preview::code_view::Answer::Formatted)
                != self.formatted_selection()
            || reply.lines.is_empty()
        {
            self.selection.set_pending(false);
            self.selection.complete_copy(cx);
            return;
        }
        let count = reply.lines.len();
        for (id, runs) in (expected..).zip(reply.lines) {
            let mut text: String = runs.into_iter().map(|(_, text)| text).collect();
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

    pub(super) fn same_selection_source(&self, text: &str) -> bool {
        let rows: Vec<&str> = text.split_inclusive('\n').collect();
        if rows.len() != self.lines.total {
            return false;
        }
        let (from, to) = self.lines.needed(self.view());
        let unchanged = self.selection.chunks.iter().all(|(n, chunk)| {
            rows.get(*n).is_some_and(|raw| {
                let original = crate::g2::doc_preview::selection::Chunk::new((*raw).to_owned());
                original.text().trim_end_matches(['\r', '\n'])
                    == chunk.text().trim_end_matches(['\r', '\n'])
            })
        });
        unchanged
            && (from..=to).all(|n| {
                self.lines.row(n).is_none_or(|runs| {
                    let shown: String = runs.iter().map(|(_, text)| text.as_str()).collect();
                    rows.get(n - 1).is_some_and(|raw| {
                        raw.trim_end_matches('\n')
                            .strip_suffix('\r')
                            .unwrap_or(raw.trim_end_matches('\n'))
                            == shown
                    })
                })
            })
    }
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
