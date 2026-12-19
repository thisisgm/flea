use super::*;

pub(crate) struct SegmentedTrack {
    pub colors: Colors,
    pub corner: f32,
}

pub(crate) fn selected_mark(ink: Hsla) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left(px(5.))
        .right(px(5.))
        .h(px(EDGE))
        .bg(ink)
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
                option
                    .relative()
                    .bg(colors.pill)
                    .text_color(colors.pill_ink)
                    .child(selected_mark(colors.pill_ink))
            })
            .when(!selected, |option| option.text_color(colors.idle))
            .when(enabled, |option| {
                option.active(move |style| style.bg(colors.secondary[2]).text_color(colors.bright))
            })
            .when(!selected && enabled, |option| {
                option.hover(move |style| style.bg(colors.hover_fill).text_color(colors.hover_ink))
            })
    }
}
