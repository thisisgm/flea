use super::*;

pub(crate) struct SegmentedTrack {
    pub colors: Colors,
    pub corner: f32,
}

impl SegmentedTrack {
    pub fn well(&self) -> Div {
        div()
            .flex()
            .min_w_0()
            .items_center()
            .p(px(3.))
            .gap(px(2.))
            .rounded(px(self.corner))
            .bg(self.colors.well)
    }

    pub fn option(&self, option: Stateful<Div>, selected: bool, enabled: bool) -> Stateful<Div> {
        let colors = self.colors;
        option
            .flex()
            .items_center()
            .justify_center()
            .py(px(3.))
            .px(px(9.))
            .rounded(px((self.corner - 3.).max(0.)))
            .when(selected, |option| {
                option.bg(colors.pill).text_color(colors.pill_ink)
            })
            .when(!selected, |option| option.text_color(colors.idle))
            .when(enabled, |option| {
                let (bg, ink) = if selected {
                    (colors.primary[2], colors.on_accent)
                } else {
                    (colors.secondary[2], colors.bright)
                };
                option.active(move |style| style.bg(bg).text_color(ink))
            })
            .when(!selected && enabled, |option| {
                option.hover(move |style| style.bg(colors.hover_fill).text_color(colors.hover_ink))
            })
    }
}
