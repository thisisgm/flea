//! The Display size scale keeps the effective stop distinct even in Follow mode.
use super::*;
use crate::controls::{Colors, SegmentedTrack};

fn stop_label(size: u32) -> SharedString {
    match size {
        9 => SharedString::new_static("9"),
        10 => SharedString::new_static("10"),
        11 => SharedString::new_static("11"),
        12 => SharedString::new_static("12"),
        14 => SharedString::new_static("14"),
        16 => SharedString::new_static("16"),
        20 => SharedString::new_static("20"),
        _ => size.to_string().into(),
    }
}

fn ruler_colors(mut colors: Colors, adjustable: bool) -> Colors {
    if !adjustable {
        use crate::palette::{color, on_ground, role};
        let well = color(colors.well);
        let quiet = role(well.mix(color(colors.idle), 0.82));
        colors.idle = on_ground(quiet, well, 4.6);
    }
    colors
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
            colors: ruler_colors(self.ink.controls, enabled),
            corner: self.corner(),
        };
        base.flex()
            .items_center()
            .pl(px(self.s().label_x()))
            .pr(self.px(PAD_X))
            .text_size(self.view.typeface.caption)
            .child(
                track
                    .well()
                    .flex_1()
                    .children(row.stops.iter().enumerate().map(|(stop, size)| {
                        let marked = stop == row.index;
                        let option = div().id(("settings-stop", stop));
                        track
                            .option(option, marked && enabled, enabled)
                            .h(px(self.s().segment_pill()))
                            .py(px(0.))
                            .flex_1()
                            .min_w_0()
                            .px(self.px(1.))
                            .when(marked, |option| option.font_weight(FontWeight::BOLD))
                            .child(
                                div()
                                    .id(("settings-stop-label", stop))
                                    .child(stop_label(*size)),
                            )
                            .when_some(index.filter(|_| enabled), |option, index| {
                                option.on_click(cx.listener(move |view, _, _, cx| {
                                    cx.stop_propagation();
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

#[cfg(test)]
#[test]
fn all_size_labels_clear_the_text_floor_on_resting_hovered_and_focused_rows() {
    use crate::palette::{color, Theme, NAME_CONTRAST};
    use flea::theme::ratio;

    for (surface, foreground, muted, accent) in [
        (0x13141c, 0xa9b1d6, 0x3e404e, 0x7aa2f7),
        (0xe8eaee, 0x303246, 0x888b96, 0x476aba),
    ] {
        let surface = gpui::rgb(surface).into();
        let foreground = gpui::rgb(foreground).into();
        let theme = Theme {
            background: surface,
            surface,
            foreground,
            muted: gpui::rgb(muted).into(),
            accent: gpui::rgb(accent).into(),
            ..Theme::default()
        };
        for enabled in [false, true] {
            let colors = ruler_colors(Colors::for_theme(theme, surface, foreground), enabled);
            for (label, plate) in [(colors.idle, colors.well), (colors.pill_ink, colors.pill)] {
                assert_eq!(color(plate).a, 1.);
                assert!(ratio(color(label).quantized(), color(plate).quantized()) >= NAME_CONTRAST);
            }
            if enabled {
                assert_eq!(color(colors.hover_fill).a, 1.);
                assert!(ratio(color(colors.hover_ink), color(colors.hover_fill)) >= NAME_CONTRAST);
            }
        }
    }
}
