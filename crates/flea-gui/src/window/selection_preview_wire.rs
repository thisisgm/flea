//! The backend lines the column's mounted views ask through, and the replies they read back.
use super::*;
use crate::g2::doc_preview::{self, markdown::CodeSource};
use crate::window::quick_look::wire::font_request;
pub(crate) use crate::window::quick_look::wire::{
    code_reply, font_reply, html_reply, markdown_answer,
};
use crate::window::{locale::Snapshot, pane::PaneHost};
use flea::{
    json::escape,
    ui_logic_doc_preview::code_view::{self, Source},
};
pub(crate) const SLOT: &str = "column";

/// A settled font can ask from a pane-only frame. Let Shell's normal sync send the other producers.
pub(super) fn take_font_asks(outbox: &Outbox) -> Vec<String> {
    outbox
        .borrow_mut()
        .extract_if(.., |line| line.starts_with(r#"{"c":"fontlook","#))
        .collect()
}

pub(super) fn send_pending(host: &mut PaneHost, lines: Vec<String>, locale: &Snapshot) {
    for line in lines {
        if let Some(backend) = host.backend.as_ref().filter(|_| !host.stopped)
            && let Err(error) = backend.line(line)
        {
            host.stopped = true;
            host.record_error(error, locale);
            break;
        }
    }
}

/// The backend lines every mounted view asks through: one token each, written to the pane's outbox.
#[derive(Clone)]
pub(crate) struct Wire(pub Outbox);
impl Wire {
    fn send(&self, line: String) {
        self.0.borrow_mut().push(line);
    }
}
impl doc_preview::code::CodeHost for Wire {
    fn ask_code(&self, slot: &str, ask: &code_view::Ask) -> u64 {
        let id = token();
        let source = match &ask.source {
            Source::Path(path) => format!(r#""path":"{}""#, escape(path)),
            Source::Text { text, name } => format!(
                r#""text":"{}","name":"{}","lang":"""#,
                escape(text),
                escape(name)
            ),
        };
        self.send(format!(
            r#"{{"c":"code","token":{id},"slot":"{}",{source},"first":{},"count":{}}}"#,
            escape(slot),
            ask.first,
            ask.count
        ));
        id
    }
    fn close_code(&self, slot: &str) {
        self.send(format!(r#"{{"c":"codeclose","slot":"{}"}}"#, escape(slot)));
    }
}
impl doc_preview::markdown::CodeHost for Wire {
    fn ask_code(&self, slot: &str, source: CodeSource, first: usize, count: usize) -> u64 {
        let id = token();
        let source = match source {
            CodeSource::Path(path) => format!(r#""path":"{}""#, escape(&path)),
            CodeSource::Text { text, name, lang } => format!(
                r#""text":"{}","name":"{}","lang":"{}""#,
                escape(&text),
                escape(&name),
                escape(&lang)
            ),
        };
        self.send(format!(
            r#"{{"c":"code","token":{id},"slot":"{}",{source},"first":{first},"count":{count}}}"#,
            escape(slot)
        ));
        id
    }
}
impl doc_preview::csv::CodeHost for Wire {
    fn code(&self, line: &dyn Fn(u64) -> String) -> u64 {
        let id = token();
        self.send(line(id));
        id
    }
}
// The archive's names ride the column's own meta ask, which asks with "archive":true.
impl doc_preview::archive::ArchiveHost for Wire {
    fn ask_meta(&self, _: &str) {}
}
impl doc_preview::html::HtmlHost for Wire {
    fn ask_html(&self, slot: &str, path: &str, width: u32, height: u32) -> u64 {
        let id = token();
        let line = flea::ui_logic_doc_preview::html::ask_line(id, slot, path, width, height);
        self.send(line);
        id
    }
    fn cancel_html(&self, slot: &str, width: u32) {
        self.send(format!(
            r#"{{"c":"html","token":{},"slot":"{}","path":"","width":{width},"height":0,"cancel":true}}"#,
            token(),
            escape(slot)
        ));
    }
}
impl doc_preview::office::OfficeHost for Wire {
    fn office(&self, path: &str, sheets: bool) -> u64 {
        let id = token();
        self.send(flea::ui_logic_doc_preview::office::request_line(
            id, path, sheets,
        ));
        id
    }
}
impl doc_preview::font::FontHost for Wire {
    fn font_look(&self, ask: &flea::ui_logic_doc_preview::font::Ask) {
        self.send(font_request(ask));
    }
}
