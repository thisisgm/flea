//! The backend lines the card's mounted views ask through, and the replies they read back.
use super::token;
use crate::g2::{doc_preview, model_preview};
use doc_preview::markdown::{CodeAnswer, CodeSource, CodeState};
use flea::{
    json::escape,
    jsondoc::Json,
    ui_logic_doc_preview::code_view::{self, Answer, Source},
};
use std::{cell::RefCell, rc::Rc};

/// The most lines one code ask returns (src/backend/codereq.rs MAX_COUNT).
const PAGE: usize = 400;

pub(super) fn code_line(token: u64, path: &str, first: usize) -> String {
    format!(
        r#"{{"c":"code","slot":"quicklook","token":{token},"path":"{}","first":{first},"count":{PAGE},"raw":true}}"#,
        escape(path)
    )
}

pub(super) fn doc_meta(
    token: u64,
    index: Option<usize>,
    path: &str,
    media: bool,
    archive: bool,
) -> String {
    let target = match index {
        Some(index) => format!(r#""row":{index}"#),
        None => format!(r#""path":"{}""#, escape(path)),
    };
    format!(
        r#"{{"c":"meta","consumer":"quickLook",{target},"token":{token},"text":false,"media":{media},"archive":{archive}}}"#
    )
}

/// Quick Look's ask slot, as the backend's samples name it.
pub(crate) const SLOT: &str = "look";
/// The slot a slow PDF's copy is asked on (src/backend/pdfcopy.rs).
pub(crate) const COPY_SLOT: &str = "quicklook";

/// The card's outbox: every view writes its asks here, and each write wakes the Shell's drain, layout-time asks included.
#[derive(Clone)]
pub(crate) struct Wire {
    lines: Rc<RefCell<Vec<String>>>,
    wake: async_channel::Sender<()>,
}
impl Wire {
    pub(crate) fn new() -> (Self, async_channel::Receiver<()>) {
        let (wake, woken) = async_channel::unbounded();
        let lines = Rc::default();
        (Self { lines, wake }, woken)
    }
    pub(crate) fn send(&self, line: String) {
        self.lines.borrow_mut().push(line);
        let _ = self.wake.try_send(());
    }
    pub(crate) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.borrow_mut())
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
// The archive's names ride the card's own meta ask, sent with "archive":true when it mounts.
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

/// Both surfaces share the specimen protocol and a single sequence of reply IDs.
pub(crate) fn font_request(ask: &flea::ui_logic_doc_preview::font::Ask) -> String {
    let slot = if ask.column { "column" } else { SLOT };
    let specimen = match &ask.inks {
        None => r#""specimen":"sheet""#.to_string(),
        Some(inks) => {
            let inks = inks.each_ref().map(|ink| format!(r#""{}""#, escape(ink)));
            format!(r#""specimen":"sheet","inks":[{}]"#, inks.join(","))
        }
    };
    let [large, medium, small] = ask.sizes;
    let scale = ask.raster_scale;
    format!(
        r#"{{"c":"fontlook","id":{},"slot":"{slot}",{specimen},"path":"{}","fg":"{}","bg":"{}","sizes":[{large},{medium},{small}],"rasterScale":{scale},"text":"{}"}}"#,
        ask.id,
        escape(&ask.path),
        escape(&ask.fg),
        escape(&ask.bg),
        escape(ask.text),
    )
}

impl doc_preview::view::CopyHost for Wire {
    fn pdf_copy(&self, path: &str, slot: &str) -> u64 {
        let id = token();
        self.send(format!(
            r#"{{"c":"pdfcopy","id":{id},"slot":"{slot}","path":"{}"}}"#,
            escape(path)
        ));
        id
    }
}
impl model_preview::seam::Wire for Wire {
    fn send(&self, line: String) -> bool {
        Wire::send(self, line);
        true
    }
}

fn number(doc: &Json, key: &str) -> usize {
    doc.get(key).and_then(Json::as_f64).unwrap_or(0.).max(0.) as usize
}

fn text(doc: &Json, key: &str) -> String {
    doc.get(key).and_then(Json::as_str).unwrap_or("").to_owned()
}

/// A `code` reply's lines: each a flat [role, text, role, text, ...] array.
fn runs(doc: &Json) -> Vec<Vec<(i64, String)>> {
    let lines = doc.get("lines").and_then(Json::as_array).unwrap_or(&[]);
    lines
        .iter()
        .map(|line| {
            line.as_array()
                .unwrap_or(&[])
                .chunks(2)
                .filter_map(|pair| match pair {
                    [role, text] => Some((role.as_f64()? as i64, text.as_str()?.to_owned())),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

/// Sample input: {"t":"code","token":4,"slot":"look","state":"styled","formatted":true,"first":1,"total":2,"lines":[[5,"fn"],[]]} (also slot "column").
pub(crate) fn code_reply(doc: &Json) -> code_view::Reply {
    let state = Answer::parse(doc.get("state").and_then(Json::as_str).unwrap_or(""));
    let state = match (state, doc.get("formatted").and_then(Json::as_bool)) {
        (Answer::Styled, Some(true)) => Answer::Formatted,
        _ => state,
    };
    code_view::Reply {
        token: number(doc, "token") as u64,
        state,
        first: doc.get("first").map_or(1, |_| number(doc, "first")),
        total: number(doc, "total"),
        lines: runs(doc),
        rev: doc.get("rev").and_then(Json::as_str).map(str::to_owned),
    }
}

pub(crate) fn markdown_answer(doc: &Json) -> CodeAnswer {
    let state = match doc.get("state").and_then(Json::as_str).unwrap_or("") {
        "styled" => CodeState::Styled,
        "plain" => CodeState::Plain,
        "binary" => CodeState::Binary,
        "large" => CodeState::Large,
        _ => CodeState::Failed,
    };
    CodeAnswer {
        token: number(doc, "token") as u64,
        state,
        total: number(doc, "total"),
        first: number(doc, "first"),
        lines: runs(doc),
    }
}

pub(crate) fn html_reply(doc: &Json) -> flea::ui_logic_doc_preview::html::Reply {
    flea::ui_logic_doc_preview::html::Reply {
        token: number(doc, "token") as u64,
        slot: text(doc, "slot"),
        state: text(doc, "state"),
        file: text(doc, "file"),
        total: number(doc, "total"),
        width: number(doc, "width") as u32,
        title: text(doc, "title"),
    }
}

/// Sample input: {"t":"fontlooked","id":4,"family":"Inter","style":"Bold","glyphs":2548,"files":["/c/a-0.png"]}.
pub(crate) fn font_reply(doc: &Json) -> flea::ui_logic_doc_preview::font::Reply {
    flea::ui_logic_doc_preview::font::Reply {
        id: number(doc, "id") as u64,
        err: doc.get("err").and_then(Json::as_str).map(str::to_owned),
        family: text(doc, "family"),
        style: text(doc, "style"),
        glyphs: number(doc, "glyphs") as u64,
        files: doc
            .get("files")
            .and_then(Json::as_array)
            .unwrap_or(&[])
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_owned)
            .collect(),
    }
}

#[test]
fn r3_code_wire_distinguishes_formatted_and_styled_in_both_slots() -> Result<(), String> {
    for slot in ["look", "column"] {
        for (flag, expected, rev) in [
            (
                r#","formatted":true,"rev":"00112233445566778899aabbccddeeff""#,
                Answer::Formatted,
                Some("00112233445566778899aabbccddeeff"),
            ),
            ("", Answer::Styled, None),
        ] {
            let line =
                format!(r#"{{"t":"code","token":4,"slot":"{slot}","state":"styled"{flag}}}"#);
            let doc = flea::jsondoc::parse(&line)?;
            let reply = code_reply(&doc);
            assert_eq!(reply.state, expected, "{slot}");
            assert_eq!(reply.rev.as_deref(), rev, "{slot}");
        }
    }
    Ok(())
}
