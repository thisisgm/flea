//! Settings section navigation and its search field.
use super::geometry::{self as g, BORDER, PAD_X, RAIL_W};
use super::marks::mark;
use super::{Ink, SettingsView, Side};
use flea::ui_logic_settings_pages::pages::SECTIONS;
use gpui::{div, prelude::*, px, Context, Div, SharedString, Window};

impl SettingsView {
    pub(super) fn rail(&self, ink: &Ink, window: &Window, cx: &mut Context<Self>) -> Div {
        let s = self.panel.scale;
        let searching = self.panel.searching();
        let mut rail = self
            .probe
            .attach(div(), "rail")
            .w(px(s.of(RAIL_W)))
            .h_full()
            .flex_none()
            .pt(px(s.of(g::RAIL_PAD_TOP)))
            .border_r_1()
            .border_color(ink.rule)
            .flex()
            .flex_col();
        if self.panel.query.is_some() {
            let field = Self::field(cx.entity(), ink, self.panel.facts.corner, &self.typeface, s);
            rail = rail.child(
                div().px(px(s.of(PAD_X))).pb(px(s.of(g::GAP))).child(
                    self.probe
                        .attach(field, "search-field")
                        .relative()
                        .child(self.search_clear(cx)),
                ),
            );
        }
        let width = s.of(RAIL_W) - BORDER - 2. * s.of(PAD_X) - s.of(g::RAIL_MARK) - s.of(g::GAP);
        let titles: Vec<_> = SECTIONS
            .iter()
            .map(|section| {
                let title = self.panel.catalog.tr(section.label);
                let lines = self.body_lines(&title, width, window);
                let extra = (s.line(g::WRAP_LINE) * lines.saturating_sub(1) as f32).ceil();
                (title, extra)
            })
            .collect();
        // Keep hit targets stable and show the full section name in the title of short cards.
        let field = if self.panel.query.is_some() {
            s.of(g::FIELD_H) + s.of(g::GAP)
        } else {
            0.
        };
        let needed = s.of(g::RAIL_PAD_TOP)
            + field
            + titles
                .iter()
                .map(|(_, extra)| s.rail_row + extra)
                .sum::<f32>();
        let expand = needed <= self.panel.pane.1 + s.of(g::PANE_FOOT);
        rail.children(
            SECTIONS
                .iter()
                .zip(titles)
                .map(|(section, (title, extra))| {
                    // While a query stands no section is current; Columns is View's own page.
                    let current = !searching
                        && (section.id == self.panel.section
                            || (self.panel.section == "columns" && section.id == "view"));
                    let keys = current && self.panel.side == Side::Rail;
                    let id = section.id;
                    let wrap = expand && extra > 0.;
                    self.probe
                        .attach(div(), format!("rail:{id}"))
                        .id(SharedString::from(format!("settings-rail-{id}")))
                        .role(gpui::Role::Button)
                        .aria_label(title.clone())
                        .aria_selected(current)
                        .when(keys && self.panel.query.is_none(), |row| {
                            row.aria_active_descendant()
                        })
                        .relative()
                        .h(px(s.rail_row + if wrap { extra } else { 0. }))
                        .flex()
                        .items_center()
                        .gap(px(s.of(g::GAP)))
                        .px(px(s.of(PAD_X)))
                        .when(current, |row| row.bg(ink.selected))
                        .when(
                            !current && crate::list::hover_wash::HoverWash::on(cx),
                            |row| {
                                let hover = ink.hover;
                                row.hover(move |s| s.bg(hover))
                            },
                        )
                        .when(keys, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left(px(-BORDER))
                                    .top_0()
                                    .bottom_0()
                                    .w(px(2.))
                                    .bg(ink.accent_frame),
                            )
                        })
                        .child(mark(
                            section.glyph,
                            s.of(g::RAIL_MARK),
                            if current {
                                ink.foreground
                            } else {
                                ink.muted_frame
                            },
                        ))
                        .child(
                            div()
                                .debug_selector(move || format!("settings-rail-label-{id}"))
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .map(|label| {
                                    if wrap {
                                        label
                                            .whitespace_normal()
                                            .line_height(px(s.line(g::WRAP_LINE)))
                                    } else {
                                        label.whitespace_nowrap().text_ellipsis()
                                    }
                                })
                                .child(SharedString::from(title)),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if !view.editor.retired {
                                view.panel.choose(id);
                                view.flush(cx);
                            }
                        }))
                }),
        )
    }
}
