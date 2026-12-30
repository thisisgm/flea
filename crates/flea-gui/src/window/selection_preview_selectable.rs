use super::{docs::Doc, Frame, Mounted, SelectionPreview};
use crate::g2::doc_preview::selection::{
    input::select_office_text,
    selectable_text::{filename_line, line, TextStyle},
};
use crate::list::Palette;
use gpui::{div, prelude::*, px, Context, Div, Window};

pub(super) fn facts(
    preview: &SelectionPreview,
    frame: &Frame,
    root: Div,
    (row, name_row, width, roles): (f32, f32, f32, &Palette),
    facts: Option<Vec<(String, String)>>,
    window: &mut Window,
    cx: &mut Context<SelectionPreview>,
) -> Div {
    let name = flea::bytename::display(&frame.subject.row.name).into_owned();
    let style = TextStyle {
        font: preview.face.font.clone(),
        size: preview.face.body,
        line: px(name_row),
        ink: preview.name_ink(frame, roles, window, cx),
    };
    let mut root = root.child(
        div()
            .debug_selector(|| "column-preview-name".into())
            .w_full()
            .flex_none()
            .overflow_hidden()
            .h(px(name_row))
            .child(filename_line(
                "preview-selectable-name",
                name,
                style,
                window,
                cx,
            )),
    );
    let (line_height, _, gap) = preview.fact_grid(frame.kind);
    let caption = |ink| TextStyle {
        font: preview.face.font.clone(),
        size: preview.face.caption,
        line: px(line_height),
        ink,
    };
    if let Some(facts) = facts {
        let (label_width, column_gap) = preview.label_column(frame.kind, &facts, width, window);
        let mut table = div()
            .debug_selector(|| "column-preview-facts".into())
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(gap));
        for (index, (label, value)) in facts.into_iter().enumerate() {
            table = table.child(
                div()
                    .debug_selector(move || format!("column-preview-fact-{index}"))
                    .flex()
                    .gap(px(column_gap))
                    .w_full()
                    .h(px(row))
                    .pt(px(1.))
                    .line_height(px(line_height))
                    .child(
                        div()
                            .debug_selector(move || format!("column-preview-label-{index}"))
                            .w(px(label_width))
                            .flex_none()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(crate::window::preview_facts::label_ink(roles))
                            .child(label),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("column-preview-value-{index}"))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(line(
                                ("preview-selectable-fact", index),
                                value,
                                caption(roles.foreground),
                                window,
                                cx,
                            )),
                    ),
            );
        }
        root = root.child(table);
    } else {
        let (kind, tail) = preview.compact(frame, cx);
        let ink = crate::window::preview_facts::line_ink(roles);
        let fixed_tail = div()
            .relative()
            .child(div().invisible().child(tail.clone()))
            .child(div().absolute().inset_0().child(line(
                "preview-selectable-compact-tail",
                tail,
                caption(ink),
                window,
                cx,
            )));
        let fitted_kind = div()
            .relative()
            .child(div().invisible().child(kind.clone()))
            .child(div().absolute().inset_0().child(line(
                "preview-selectable-compact-kind",
                kind,
                caption(ink),
                window,
                cx,
            )));
        root = root.child(crate::window::preview_facts::compact_facts_line(
            fitted_kind,
            fixed_tail,
            row,
            line_height,
            roles,
        ));
    }
    root
}

impl SelectionPreview {
    pub(crate) fn select_all_text(&self, window: &mut Window, cx: &mut gpui::App) {
        let Some(frame) = self.presented() else {
            return;
        };
        match &frame.mounted {
            Mounted::Doc(Doc::Font(view))
                if self.loading_frame(frame) || !view.read(cx).drawn() => {}
            Mounted::Pdf(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            Mounted::Doc(doc) => doc.select_all_text(window, cx),
            _ => {}
        }
    }

    pub(crate) fn toggle_document_source(&self, cx: &mut gpui::App) -> bool {
        let Some(Frame {
            mounted: Mounted::Doc(doc),
            ..
        }) = self.presented()
        else {
            return false;
        };
        match doc {
            Doc::Markdown(view) => {
                view.update(cx, |view, cx| view.action("markdownView", cx));
            }
            Doc::Html(view) => view.update(cx, |view, cx| {
                use flea::ui_logic_doc_preview::html::View;
                let next = if view.doc.source_view() {
                    View::Rendered
                } else {
                    View::Source
                };
                view.set_view(next, cx);
            }),
            _ => return false,
        }
        true
    }
}

impl Doc {
    fn select_all_text(&self, window: &mut Window, cx: &mut gpui::App) {
        match self {
            Self::Code(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            Self::Markdown(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            Self::Table(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            Self::Archive(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
            Self::Html(view) => {
                let source = view
                    .read(cx)
                    .source
                    .clone()
                    .filter(|_| view.read(cx).doc.source_view());
                if let Some(source) = source {
                    source.update(cx, |view, cx| view.select_all_text(window, cx));
                }
            }
            Self::Office(view) => select_office_text(view, window, cx),
            Self::Font(view) => view.update(cx, |view, cx| view.select_all_text(window, cx)),
        }
    }
}
