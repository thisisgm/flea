use super::{output, OutputView};

pub(super) const LAYOUTS: &[&str] = &["Row", "Column", "Grid"];
pub(super) const SPACINGS: &[&str] = &["None", "Small", "Large"];
pub(super) const BACKGROUNDS: &[&str] = &["Transparent", "White", "Black"];

#[derive(Clone, Copy)]
pub(in crate::g2::print_convert) struct CombineWidths {
    pub(super) left: f32,
    pub(super) layout: f32,
    pub(super) spacing: f32,
    pub(super) columns: f32,
    pub(super) format: f32,
    background: f32,
}

impl CombineWidths {
    pub(in crate::g2::print_convert) fn measure(
        view: &OutputView,
        face: &crate::list::Typeface,
        window: &gpui::Window,
    ) -> Self {
        use crate::controls::SegmentedTrack;
        let caption = |title: String| {
            let (title, tracking) = super::c::caption(view, &title);
            crate::g2::status_feedback::caption::measure(
                title,
                face.font.clone(),
                gpui::px(view.scale.caption),
                gpui::px(tracking),
                window,
            )
        };
        let group = |title, options: &[&str]| {
            let widths = options.iter().map(|label| {
                SegmentedTrack::label_width(&super::c::choice_label(view, label), face, window)
            });
            let well = SegmentedTrack::width(view.scale.segments(), widths, options.len());
            (well.max(caption(title).ceil()), well)
        };
        let catalog = &view.catalog;
        let (layout_group, layout) = group(catalog.tr("dialogs.output.layout"), LAYOUTS);
        let (spacing_group, spacing) = group(catalog.tr("dialogs.output.spacing"), SPACINGS);
        Self {
            left: layout_group.max(spacing_group),
            layout,
            spacing,
            columns: view
                .scale
                .of(59.)
                .max(caption(catalog.tr("dialogs.output.columns")).ceil()),
            format: group(catalog.tr("dialogs.output.format"), output::COMBINE_FORMATS).0,
            background: group(catalog.tr("dialogs.output.background"), BACKGROUNDS).0,
        }
    }

    fn right(self, scale: crate::g2::type_scale::TypeScale) -> f32 {
        (self.columns + scale.of(24.) + self.format).max(self.background)
    }

    pub(in crate::g2::print_convert) fn total(
        self,
        scale: crate::g2::type_scale::TypeScale,
    ) -> f32 {
        self.left + scale.of(24.) + self.right(scale)
    }
}
