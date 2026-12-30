use super::{Doc, Look, Mounted, SelectionPreview};
use crate::{
    g2::doc_preview::{code, csv::TablePalette},
    list::Palette,
    palette::Theme,
    window::glass::producers,
};
use gpui::{App, Context, Hsla, Window};

impl Look {
    pub(super) fn on_ground(&self, window: &Window, cx: &App) -> Option<Self> {
        let theme = producers::document_theme(window, cx);
        if theme == self.theme {
            return None;
        }
        let muted = Palette::inherited(&window.text_style(), self.theme)
            .text_inks(window, cx)
            .muted;
        Some(Self {
            theme,
            muted,
            ..self.clone()
        })
    }
}

pub(super) fn code_inks(t: Theme, muted: Hsla) -> code::Palette {
    let [red, green, yellow, blue, magenta, cyan] = t.code_inks;
    code::Palette {
        foreground: t.foreground,
        muted,
        muted_frame: t.muted_frame,
        gutter: t.gutter,
        inks: [t.foreground, red, green, yellow, blue, magenta, cyan],
    }
}

impl SelectionPreview {
    pub(in crate::window::selection_preview) fn sync_document_inks(
        &mut self,
        raw: Theme,
        muted: Hsla,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let theme = producers::document_theme(window, cx);
        if self.sync_font(theme, muted, window.scale_factor(), cx) {
            // Send new font requests through the pane observer after this draw.
            let preview = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = preview.update(cx, |_, cx| cx.notify());
            });
        }
        let active = (theme != raw).then_some(theme);
        if std::mem::replace(&mut self.document_inks, active) == active {
            return;
        }
        for frame in [self.pending.as_ref(), self.drawn.as_ref()]
            .into_iter()
            .flatten()
        {
            if let Mounted::Doc(doc) = &frame.mounted {
                doc.restyle_inks(theme, muted, cx);
            }
        }
    }
}

impl Doc {
    pub(crate) fn restyle_inks(&self, theme: Theme, muted: Hsla, cx: &mut App) {
        let table_inks = TablePalette {
            foreground: theme.foreground,
            bright: theme.foreground,
            muted,
        };
        match self {
            Self::Code(view) => view.update(cx, |view, cx| {
                view.palette = code_inks(theme, muted);
                cx.notify();
            }),
            Self::Markdown(view) => view.update(cx, |view, cx| {
                view.restyle_inks(theme, muted, cx);
            }),
            Self::Table(view) => view.update(cx, |view, cx| {
                view.palette = table_inks;
                cx.notify();
            }),
            Self::Archive(view) => view.update(cx, |view, cx| {
                view.palette.foreground = theme.foreground;
                view.palette.muted = theme.muted;
                view.palette.muted_frame = theme.muted_frame;
                cx.notify();
            }),
            Self::Html(view) => view.update(cx, |view, cx| {
                view.set_source_inks(code_inks(theme, muted), cx)
            }),
            Self::Office(view) => view.read(cx).table.clone().update(cx, |view, cx| {
                view.palette = table_inks;
                cx.notify();
            }),
            Self::Font(_) => {} // The font specimen also tracks unmodified palette and text-size changes.
        }
    }
}
