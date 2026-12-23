//! The Display size scale keeps the effective stop distinct even in Follow mode.
use super::*;
use crate::controls::SegmentedTrack;

fn stop_label(size: u32, catalog: &flea::i18n::I18n) -> SharedString {
    catalog.locale().localize_number(&size.to_string()).into()
}

impl Rows<'_> {
    pub(super) fn ruler(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let index = line.index.or(line.hit);
        let hit = line.hit;
        let generation = self.view.panel.generation;
        let enabled = row.on && row.available && !row.inert;
        let track = SegmentedTrack {
            colors: self.ink.controls,
            corner: self.corner(),
            metrics: self.s().segments(),
        };
        let catalog = &self.view.panel.catalog;
        let setting = catalog.tr("settings.row.text_size");
        base.flex()
            .items_center()
            .pl(px(self.s().label_x()))
            .pr(self.px(PAD_X))
            .text_size(self.view.typeface.caption)
            .child(
                track
                    .well()
                    .relative()
                    .top(px(-self.s().ruler_lift()))
                    .flex_1()
                    .children(row.stops.iter().enumerate().map(|(stop, size)| {
                        let marked = stop == row.index;
                        let size = *size;
                        let label = stop_label(size, catalog);
                        let option = crate::accessibility::button(
                            self.view
                                .probe
                                .masked(div(), &format!("ruler-hit:{size}"))
                                .id(("settings-stop", stop)),
                            format!("{setting}: {label}"),
                            Some(marked),
                            enabled,
                        );
                        track
                            .option(
                                option,
                                self.view
                                    .probe
                                    .masked(div().relative(), &format!("ruler-label:{size}"))
                                    .id(("settings-stop-label", stop))
                                    .child(SegmentedTrack::label(label, marked)),
                                marked,
                                enabled,
                                crate::list::hover_wash::HoverWash::on(cx),
                            )
                            .flex_1()
                            .when_some(index.filter(|_| enabled), |option, index| {
                                option.on_click(cx.listener(move |view, event, _, cx| {
                                    cx.stop_propagation();
                                    if matches!(event, gpui::ClickEvent::Mouse(_))
                                        && !view
                                            .probe
                                            .has_pointer_room(&format!("ruler-hit:{size}"))
                                    {
                                        return;
                                    }
                                    view.press_ruler_stop(generation, index, hit, stop, cx);
                                }))
                            })
                    })),
            )
    }
}

impl SettingsView {
    fn press_ruler_stop(
        &mut self,
        generation: u64,
        index: usize,
        hit: Option<usize>,
        stop: usize,
        cx: &mut Context<Self>,
    ) {
        if self.shown_row(generation, index, hit).is_some_and(|row| {
            row.kind == Kind::Ruler
                && row.on
                && row.available
                && !row.inert
                && stop < row.stops.len()
                && stop != row.index
        }) {
            self.panel.press_shown(index, hit, Press::Pick(stop));
            self.flush(cx);
        }
    }
}

#[cfg(test)]
#[gpui::test]
fn ruler_stops_require_a_live_session_and_the_current_row(cx: &mut gpui::TestAppContext) {
    let view = cx.update(|cx| {
        use gpui::AppContext as _;
        cx.new(|cx| {
            let mut panel =
                crate::g2::settings_pages::tests::panel(r#"{"display":{"textSize":{"mode":14}}}"#);
            panel.show_section("display");
            SettingsView::new(panel, cx)
        })
    });
    view.update(cx, |view, cx| {
        let (index, row) = view
            .panel
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.kind == Kind::Ruler)
            .unwrap();
        assert!(row.on);
        let stale = view.panel.generation;
        let original = view.panel.document().clone();
        view.panel.query_changed("appearance".to_owned());
        view.press_ruler_stop(stale, index, None, 0, cx);
        assert_eq!(view.panel.document(), &original);
        view.panel.query_changed(String::new());
        view.press_ruler_stop(stale, index, None, 0, cx);
        assert_eq!(view.panel.document(), &original);
        let current = view.panel.generation;
        view.press_ruler_stop(current, index, None, 0, cx);
        assert_ne!(view.panel.document(), &original);
        let updated = view.panel.document().clone();
        let after = view.panel.generation;
        view.editor.retire();
        view.press_ruler_stop(after, index, None, 1, cx);
        assert_eq!(view.panel.document(), &updated);
    });
}
