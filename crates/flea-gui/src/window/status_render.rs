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
        let line = self.message_line();
        let message = line.read(cx);
        let reserve = message.jobs_min_room(&typeface, window);
        let undo_room = message.jobs_undo_room(&typeface, window);
        let with_jobs = reserve.is_some();
        let receipt_reserve = undo_room
            .zip(reserve)
            .map(|(undo, reserve)| undo.max(reserve));
        let disk_reserve = receipt_reserve.or(reserve);
        let width = self.width;
        let gutter = 14.;
        let room_for = |counts: f32| (width - 4. * gutter - counts).max(0.);
        let (mut available, disk, disk_label, counts_label, counts_text) = {
            let mut measure = self.lines.prepare(
                (self.counts.clone(), self.filesystem.clone()),
                self.width,
                typeface.caption,
                style,
                window,
            );
            let count_width = measure(&self.counts).min(self.zone_width);
            // HIG locked-menu lets the full notice use the count zone's unpainted space.
            let mut available = room_for(count_width);
            let full = measure(&self.filesystem);
            let compact_disk = self.disk_capacity.as_ref().filter(|_| {
                disk_reserve.is_some_and(|reserve| {
                    full.ceil() > Self::jobs_disk_cap(self.zone_width, available)
                        || full.ceil() + reserve > available
                })
            });
            let label = compact_disk.unwrap_or(&self.filesystem).clone();
            let disk = measure(&label);
            let mut counts_label = &self.counts;
            // Give an Undo receipt the space reclaimed by the shorter selection label.
            if receipt_reserve.is_some_and(|reserve| disk.ceil() + reserve > available)
                && let Some(compact) = &self.compact_counts
            {
                let compact_width = measure(compact);
                if compact_width < count_width {
                    counts_label = compact;
                    available = room_for(compact_width);
                }
            }
            let counts = counts::elided(counts_label, self.zone_width, measure);
            (available, disk, label, counts_label.clone(), counts)
        };
        let disk_zone = self.disk_zone(disk, available, with_jobs, cx);
        let disk_width = disk.min(disk_zone);
        let (mut disk_width, plate_outset) = if with_jobs {
            (
                disk_width.ceil(),
                crate::g2::status_feedback::line::JOBS_PAD_X,
            )
        } else {
            (disk_width, 0.)
        };
        // The painted lane rounds to whole pixels, including when counts have a fractional width.
        let show_disk = undo_room.is_none_or(|needed| needed <= (available - disk_width).round());
        let right = if show_disk {
            2. * gutter
        } else {
            disk_width = 0.;
            available += gutter;
            gutter
        };
        let show_counts = undo_room.is_none_or(|needed| needed <= available.round());
        if !show_counts {
            available = (width - gutter - right).max(0.);
        }
        let room = (available - disk_width).max(0.);
        if with_jobs {
            line.update(cx, |line, _| line.set_jobs_room(room));
        }
        let hair = theme.rule(ink.foreground, crate::list::HAIRLINE);
        self.counts_text = if show_counts {
            counts_text.layout().clone()
        } else {
            Default::default()
        };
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
            .when(show_counts, |root| {
                root.child(
                    text(
                        "counts",
                        self.zone_width,
                        counts_label,
                        counts_text.into_any_element(),
                    )
                    .absolute()
                    .left(px(14.)),
                )
            })
            .when(show_disk, |root| {
                root.child(
                    text(
                        "disk",
                        disk_zone,
                        disk_label.clone(),
                        disk_label.into_any_element(),
                    )
                    .absolute()
                    .right(px(14.))
                    .text_right(),
                )
            })
            .child(
                self.painted.watch(
                    div()
                        .absolute()
                        .right(px(right + disk_width - plate_outset))
                        .w(px(room + plate_outset))
                        .h(px(height))
                        .child(line),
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
