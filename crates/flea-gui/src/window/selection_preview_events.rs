use super::*;
use gpui::Window;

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
        if text("t") == "meta" {
            if let Some(frame) = self
                .drawn
                .as_mut()
                .filter(|frame| frame.kind == Kind::Folder && frame.generation == number("token"))
            {
                frame.meta = Some(doc.clone());
                frame.facts = flea::ui_logic_preview_core::meta::parse(line);
                cx.notify();
                return true;
            }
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
