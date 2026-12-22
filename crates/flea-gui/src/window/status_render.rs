use super::*;

impl Render for Footer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        crate::window::motion_frame::built(crate::window::motion_frame::Slot::Footer, cx);
        self.painted.clear();
        let theme = crate::window::glass::producers::chrome_theme(window, cx);
        let ink = Palette::inherited(&window.text_style(), theme);
        let typeface = Typeface::for_window(window, cx);
        let height = Metrics::for_typeface(&typeface).chrome;
        let style = gpui::TextStyle {
            font_family: typeface.font.family.clone(),
            font_size: typeface.caption.into(),
            ..window.text_style()
        };
        let (count_width, disk, counts_text) = {
            let mut measure = self.lines.prepare(
                (self.counts.clone(), self.filesystem.clone()),
                self.width,
                typeface.caption,
                style,
                window,
            );
            let count_width = measure(&self.counts).min(self.zone_width);
            let disk = measure(&self.filesystem);
            (
                count_width,
                disk,
                counts::elided(&self.counts, self.zone_width, measure),
            )
        };
        // HIG locked-menu lets the full notice use the count zone's unpainted space.
        let available = (self.width - 4. * 14. - count_width).max(0.);
        let disk_zone = self.disk_zone(disk, available, cx);
        let disk_width = disk.min(disk_zone);
        let room = (available - disk_width).max(0.);
        let hair = theme.rule(ink.foreground, crate::list::HAIRLINE);
        self.counts_text = counts_text.layout().clone();
        // A block zone, not a flex row: only a text given its zone's width is cut with the ellipsis StatusBar.qml draws.
        let text = |name, width, value: SharedString, child: gpui::AnyElement| {
            let element = self.painted.watch(
                div()
                    .relative()
                    .w(px(width))
                    .h(px(height))
                    .line_height(px(height))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(child),
                name,
                value.clone(),
            );
            if name == "counts" {
                crate::visual::geometry::label(
                    element,
                    "status-text".into(),
                    "status".into(),
                    value,
                    0.,
                    false,
                    self.probe.clone(),
                )
            } else {
                element
            }
        };
        let root = div()
            .relative()
            .w_full()
            .h(px(height))
            .flex_none()
            .border(self.border_width)
            // HIG list and rail-favorites: the status bar stands on --surface under its --hair edge.
            .child(crate::window::glass::producers::status_backdrop(
                theme.surface,
            ))
            .font_family(typeface.font.family)
            .text_size(typeface.caption)
            .text_color(ink.foreground)
            .child(div().absolute().top_0().w_full().h(px(1.)).bg(hair))
            .child(
                text(
                    "counts",
                    self.zone_width,
                    self.counts.clone(),
                    counts_text.into_any_element(),
                )
                .absolute()
                .left(px(14.)),
            )
            .child(
                text(
                    "disk",
                    disk_zone,
                    self.filesystem.clone(),
                    self.filesystem.clone().into_any_element(),
                )
                .absolute()
                .right(px(14.))
                .text_right(),
            )
            .child(
                self.painted.watch(
                    div()
                        .absolute()
                        .right(px(28. + disk_width))
                        .w(px(room))
                        .h(px(height))
                        .child(self.message_line()),
                    "lane",
                    SharedString::default(),
                ),
            );
        let footer = div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.painted.watch(root, "frame", SharedString::default()))
            .children(
                self.message_line()
                    .read_with(cx, |line, cx| line.detail(window, cx)),
            );
        #[cfg(test)]
        let footer = paint_tests::watch(footer, self, cx);
        footer
    }
}
