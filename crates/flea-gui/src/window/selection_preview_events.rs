use super::*;
use docs::Doc;
use gpui::Window;
use wire::{code_reply, html_reply, markdown_answer, SLOT};

impl SelectionPreview {
    pub(crate) fn on_line(
        &mut self,
        doc: &Json,
        line: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = |key| doc.get(key).and_then(Json::as_str).unwrap_or("");
        let number = |key| doc.get(key).and_then(Json::as_f64).unwrap_or(-1.) as u64;
        // A drawn document keeps asking as it scrolls, so its later replies go to it as well as the pending one.
        let mut taken = false;
        for frame in [self.drawn.as_ref(), self.pending.as_ref()]
            .into_iter()
            .flatten()
        {
            if let Mounted::Doc(view) = &frame.mounted {
                let path = frame.subject.path();
                let mine = text("t") != "meta" || number("token") == frame.generation;
                taken |= mine && view.on_line(doc, line, &path, window, cx);
            }
        }
        if text("t") == "meta"
            && let Some(frame) = self
                .drawn
                .as_mut()
                .filter(|frame| frame.kind == Kind::Folder && frame.generation == number("token"))
        {
            frame.meta = Some(doc.clone());
            frame.facts = flea::ui_logic_preview_core::meta::parse(line);
            cx.notify();
            return true;
        }
        let Some(frame) = self.pending.as_mut() else {
            return taken;
        };
        match text("t") {
            "meta" if number("token") == frame.generation => {
                frame.meta = Some(doc.clone());
                frame.facts = flea::ui_logic_preview_core::meta::parse(line);
            }
            "thumbed" if number("row") as usize == frame.subject.index => {
                if !frame.accept_thumbnail(doc) {
                    return taken;
                }
                // PaneWire.onThumbed answers the row too: the cursor row's own thumbnail lands from the same reply.
                cx.notify();
                return taken;
            }
            "model3d" => {
                if let Mounted::Model(model) = &frame.mounted {
                    let accepted = model.update(cx, |model, cx| model.on_line(line, cx));
                    if accepted && text("thumbnail").starts_with('/') {
                        frame.source = Some(std::path::PathBuf::from(text("thumbnail")).into());
                    }
                    return accepted;
                }
                return taken;
            }
            "pdfcopied" => {
                if let Mounted::Pdf(pdf) = &frame.mounted {
                    pdf.update(cx, |pdf, cx| {
                        pdf.copied(
                            number("id"),
                            text("path"),
                            text("err"),
                            doc.get("stalled").and_then(Json::as_bool) == Some(true),
                            cx,
                        )
                    });
                } else {
                    return taken;
                }
            }
            _ => return taken,
        }
        cx.notify();
        true
    }
}

impl Doc {
    /// One backend line for this view; true when it took it.
    fn on_line(
        &self,
        doc: &Json,
        line: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<SelectionPreview>,
    ) -> bool {
        let kind = doc.get("t").and_then(Json::as_str).unwrap_or("");
        let slot = doc.get("slot").and_then(Json::as_str).unwrap_or("");
        match (self, kind) {
            (_, "code") if slot.split(':').next() != Some(SLOT) => false,
            (Doc::Code(view), "code") => {
                let reply = code_reply(doc);
                let mine = view.read(cx).owns_reply(reply.token);
                view.update(cx, |view, cx| view.reply(reply, cx));
                mine
            }
            (Doc::Markdown(view), "code") => {
                view.update(cx, |view, cx| view.code_answered(markdown_answer(doc), cx));
                true
            }
            (Doc::Table(view), "code") => view.update(cx, |view, cx| view.answered(line, cx)),
            (Doc::Html(view), "code") => {
                let Some(source) = view.read(cx).source.clone() else {
                    return false;
                };
                source.update(cx, |code, cx| code.reply(code_reply(doc), cx));
                true
            }
            (Doc::Office(view), "code") => view
                .read(cx)
                .table
                .clone()
                .update(cx, |table, cx| table.answered(line, cx)),
            (Doc::Html(view), "html") if slot == SLOT => {
                view.update(cx, |view, cx| view.reply(html_reply(doc), cx));
                true
            }
            (Doc::Office(view), _) => view.update(cx, |view, cx| view.reply(line, window, cx)),
            (Doc::Archive(view), "meta") => {
                let Some(meta) = flea::ui_logic_preview_core::meta::parse(line) else {
                    return false;
                };
                let names = meta.names.into_iter().map(|e| (e.name, e.is_dir)).collect();
                let archive = flea::ui_logic_doc_preview::archive::Meta {
                    entries: meta.entries.unwrap_or(0),
                    unpacked: meta.unpacked,
                    failed: meta.archive_failed,
                    names,
                };
                view.update(cx, |view, cx| view.answered(path, archive, cx))
            }
            (Doc::Font(view), "fontlooked") => super::font::answer(view, doc, cx),
            _ => false,
        }
    }
}
