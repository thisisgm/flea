use flea::{i18n::I18n, ui_logic_doc_preview::viewer};

/// Quick Look's strip as the host's chrome bar draws it, every string already through the catalog.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// The counter beside the pager, "1 / 3", None until the pages are known.
    pub counter: Option<String>,
    /// The controls in drawing order with their glyph names and accessible names.
    pub items: Vec<(viewer::Item, &'static str, String)>,
}

impl Bar {
    pub(crate) fn pages(
        viewer: &viewer::Viewer,
        page: usize,
        drawn: usize,
        count: usize,
        first: Option<usize>,
        i18n: &I18n,
    ) -> Self {
        let counter = viewer::counter(drawn, count).map(|(drawn, count)| {
            i18n.tr_args(
                "document.pdf_page_count",
                &[&drawn.to_string(), &viewer::count_text(count, first)],
            )
        });
        let items = viewer
            .strip(page, count)
            .into_iter()
            .map(|item| (item, item.control.glyph(), i18n.tr(item.control.name_key())))
            .collect();
        Self { counter, items }
    }
}
