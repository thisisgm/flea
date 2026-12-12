//! Settings row controls, including the segmented and stepped choice presentations.
use super::g::{CHIP_GAP, CHIP_H};
use super::*;
use flea::ui_logic_settings_pages::{visible::marks, Text};
use gpui::{canvas, fill, point, size, Bounds};

impl Rows<'_> {
    /// The mark slot every control row keeps, open where the board gives the row no mark.
    fn slot(&self, row: &Row) -> Div {
        let urgent = row.role == Role::Error;
        let ink = if urgent {
            self.ink.error
        } else {
            self.ink.muted_frame
        };
        let s = self.s();
        let drawn = match (row.mark, row.glyph) {
            ("", "") => None,
            ("", glyph) => Some(mark(glyph, s.of(g::ROW_MARK), ink)),
            ("flea", _) => Some(mark("flea", s.of(g::ROW_MARK), ink)),
            (brand, _) => Some(mark(brand, s.of(g::BRAND_MARK), ink)),
        };
        div()
            .w(self.px(MARK_SLOT))
            .h(self.px(g::ROW_MARK))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(drawn)
    }

    /// A label and its control: value, caption, segment or chevron, lock, box, in SettingsRow.qml's order.
    pub(super) fn control(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        wrapped: bool,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let catalog = &self.view.panel.catalog;
        let urgent = row.role == Role::Error;
        let label_ink = if urgent {
            ink.error
        } else if matches!(row.kind, Kind::Lock | Kind::Fact) {
            ink.muted
        } else {
            ink.foreground
        };
        let segment = row.kind == Kind::Choice && line.segment && row.labels.len() > 1;
        let steps = row.kind == Kind::Choice && !segment;
        let width = self.view.panel.pane.0;
        let shows_value = matches!(row.kind, Kind::Fact | Kind::Action)
            || steps
            || (row.kind == Kind::Check && !row.value.is_empty());
        let value_ink = if row.role == Role::Accent {
            ink.accent
        } else if steps
            || row.role == Role::Live
            || (line.lifted && matches!(row.value, Text::List(_)))
        {
            ink.foreground
        } else {
            ink.muted
        };
        let index = line.index.or(line.hit);
        let hit = line.hit;
        let room = line.room.unwrap_or(g::Room {
            label: 0.,
            value: width * g::VALUE_SHARE,
            caption: (width * g::CAPTION_SHARE).round(),
        });
        let value = if line.summary.is_empty() {
            div()
                .max_w(px(room.value))
                .whitespace_nowrap()
                .text_color(value_ink)
                .map(|value| {
                    if row.elide_head {
                        value.text_ellipsis_start()
                    } else {
                        value.text_ellipsis()
                    }
                })
                .child(SharedString::from(row.value.resolve(catalog)))
        } else {
            div()
                .debug_selector(|| "settings-summary".to_owned())
                .w(px(room.value.floor()))
                .flex_none()
                .flex()
                .flex_col()
                .text_right()
                .whitespace_normal()
                .line_height(px(self.s().line(g::WRAP_LINE)))
                .text_color(value_ink)
                .children(
                    line.summary
                        .iter()
                        .map(|text| div().child(SharedString::from(text.clone()))),
                )
        };
        base.flex()
            .items_center()
            .gap(self.px(GAP))
            .px(self.px(PAD_X))
            .child(self.slot(row))
            .child(self.label(line, label_ink, wrapped))
            .when(shows_value, |line| line.child(value))
            .when(!row.caption.is_empty(), |line| {
                line.child(
                    div()
                        .max_w(px(room.caption))
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(self.view.typeface.caption)
                        .text_color(ink.muted)
                        .child(SharedString::from(row.caption.resolve(catalog))),
                )
            })
            .when(segment, |line| {
                line.child(self.segment(row, index, hit, cx))
            })
            .when(steps || (row.kind == Kind::Action && !row.inert), |line| {
                line.child(
                    div()
                        .id(("settings-chevron", index.unwrap_or(0)))
                        .child(mark(
                            crate::locale_geometry::trailing_chevron(
                                crate::locale_geometry::Direction::from_locale(catalog.locale())
                                    .is_rtl(),
                            ),
                            self.s().of(MARK_SLOT),
                            ink.muted_frame,
                        ))
                        .when_some(index.filter(|_| steps), |chevron, index| {
                            chevron.on_click(cx.listener(move |view, _, _, cx| {
                                view.panel.press_shown(index, hit, Press::Step);
                                view.flush(cx);
                                cx.stop_propagation();
                            }))
                        }),
                )
            })
            .when(row.kind == Kind::Lock, |line| {
                line.child(mark("lock", self.s().of(MARK_SLOT), ink.muted_frame))
            })
            .when(row.kind == Kind::Check, |line| {
                line.child(check(row_state(row), ink, self.corner(), self.s()))
            })
    }

    /// Words keep their frames and View's marks stand bare. Both underline the current choice.
    fn segment(
        &self,
        row: &Row,
        index: Option<usize>,
        hit: Option<usize>,
        cx: &mut Context<SettingsView>,
    ) -> Div {
        let ink = self.ink;
        let catalog = &self.view.panel.catalog;
        let glyphs = marks(row);
        let cells = row.labels.iter().enumerate().map(|(stop, label)| {
            let current = *label == row.value;
            let tone = if current {
                ink.foreground
            } else {
                ink.muted_frame
            };
            let cell = self
                .view
                .probe
                .attach(div(), format!("choice:{}:{stop}", row.id))
                .id(("settings-cell", stop))
                .relative()
                .flex_none();
            let cell = if glyphs {
                let glyph = row
                    .values
                    .get(stop)
                    .map_or("file", |value| view_mark(value));
                cell.child(mark(glyph, self.s().of(g::VIEW_MARK), tone))
            } else {
                cell.h(self.px(CHIP_H))
                    .min_w(self.px(CHIP_H))
                    .px(self.px(g::CHIP_PAD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .rounded(px(self.corner()))
                    .border_color(tone)
                    .text_size(self.view.typeface.caption)
                    .text_color(if current { ink.foreground } else { ink.muted })
                    .child(SharedString::from(label.resolve(catalog)))
            };
            let cell = cell.when(current, |cell| {
                // Keep one pixel clear of the frame without taking space from the label.
                let border = if glyphs { 0. } else { g::BORDER };
                let width = self.px(g::VIEW_MARK);
                let accent = ink.accent_frame;
                cell.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let width = window.pixel_snap(width);
                            let left = window.pixel_snap(bounds.center().x - width / 2.);
                            let top = window.pixel_snap(bounds.top());
                            let line = Bounds::new(
                                point(left, top),
                                size(width, window.pixel_snap(bounds.size.height)),
                            );
                            window.paint_quad(fill(line, accent));
                        },
                    )
                    .absolute()
                    .left_0()
                    .bottom(px(-3. - border))
                    .w_full()
                    .h(px(2.)),
                )
            });
            (cell, stop, current)
        });
        let mut out = div()
            .flex()
            .items_center()
            .gap(self.px(if glyphs { g::VIEW_MARK_GAP } else { CHIP_GAP }))
            .when(glyphs, |strip| strip.mr(self.px(GAP)).mt(self.px(-2.)));
        for (cell, stop, current) in cells {
            out = out.child(cell.when_some(index, |cell, index| {
                cell.when(!current, |cell| cell.cursor_pointer())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if !current {
                            view.panel.press_shown(index, hit, Press::Pick(stop));
                            view.flush(cx);
                        }
                        cx.stop_propagation();
                    }))
            }));
        }
        out
    }
}

/// The view a Last-used view value names, as its mark.
fn view_mark(value: &str) -> &'static str {
    match value {
        "columns" => "columns",
        "grid" => "grid",
        "dual" => "dual",
        _ => "list",
    }
}
