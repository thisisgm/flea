//! The Display size scale keeps the effective stop distinct even in Follow mode.
use super::*;
use crate::palette::{color, NAME_CONTRAST};
use flea::theme::ensure_ratio;

const RULER: &str = "settings-size-ruler";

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

fn stop_ink(ink: &Ink, marked: bool, wash: Option<Hsla>) -> Hsla {
    let surface = color(ink.surface);
    let ground = wash.map_or(surface, |fill| color(fill).over(surface));
    let text = if marked { ink.foreground } else { ink.muted };
    let raised = ensure_ratio(color(text).quantized(), ground.quantized(), NAME_CONTRAST);
    crate::palette::role(raised.alpha(1.))
}

impl Rows<'_> {
    pub(super) fn ruler(
        &self,
        base: gpui::Stateful<Div>,
        line: &Line<'_>,
        cx: &mut Context<SettingsView>,
    ) -> gpui::Stateful<Div> {
        let row = line.row;
        let ink = self.ink;
        let labels = |wash| [false, true].map(|marked| stop_ink(ink, marked, wash));
        let normal = labels(line.fill(ink));
        let hovered = line
            .hoverable(cx)
            .then(|| labels(Some(ink.foreground.opacity(crate::controls::ROW_HOVER))));
        let index = line.index.or(line.hit);
        let hit = line.hit;
        let generation = self.view.panel.generation;
        base.flex()
            .when(hovered.is_some(), |row| row.group(RULER))
            .gap(self.px(2.))
            .pt(self.px(7.))
            .pl(px(self.s().label_x()))
            .pr(self.px(PAD_X))
            .text_size(self.view.typeface.caption)
            .children(row.stops.iter().enumerate().map(|(stop, size)| {
                let marked = stop == row.index;
                div()
                    .id(("settings-stop", stop))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .id(("settings-stop-label", stop))
                            .h(self.px(18.))
                            .line_height(self.px(18.))
                            .text_color(normal[marked as usize])
                            .when_some(hovered, |label, colors| {
                                label.group_hover(RULER, move |s| {
                                    s.text_color(colors[marked as usize])
                                })
                            })
                            .when(marked, |label| label.font_weight(FontWeight::BOLD))
                            .child(stop_label(*size)),
                    )
                    .child(
                        div()
                            .w(self.px(if marked { 3. } else { 2. }))
                            .h(self.px(if marked { 5. } else { 3. }))
                            .opacity(if marked { 1. } else { 0.4 })
                            .bg(if row.on && marked {
                                ink.accent
                            } else {
                                ink.muted_frame
                            }),
                    )
                    .when_some(index.filter(|_| row.on), |tick, index| {
                        tick.on_click(cx.listener(move |view, _, _, cx| {
                            cx.stop_propagation();
                            view.press_ruler_stop(generation, index, hit, stop, cx);
                        }))
                    })
            }))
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
    use flea::theme::ratio;
    let mut panel = crate::g2::settings_pages::tests::panel("{}");
    panel.show_section("display");
    let (index, row) = panel
        .rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.kind == Kind::Ruler)
        .unwrap();
    for (surface, foreground, muted, accent) in [
        (0x13141c, 0xa9b1d6, 0x3e404e, 0x7aa2f7),
        (0xe8eaee, 0x303246, 0x888b96, 0x476aba),
    ] {
        let ink = Ink::mixed(Ink {
            surface: gpui::rgb(surface).into(),
            foreground: gpui::rgb(foreground).into(),
            muted: gpui::rgb(muted).into(),
            accent: gpui::rgb(accent).into(),
            ..Ink::default()
        });
        let surface = color(ink.surface);
        for (wash, ground) in [
            (Line::row(row, index, false).fill(&ink), surface),
            (
                Some(ink.foreground.opacity(crate::controls::ROW_HOVER)),
                color(ink.foreground.opacity(crate::controls::ROW_HOVER)).over(surface),
            ),
            (
                Line::row(row, index, true).fill(&ink),
                color(ink.foreground.opacity(crate::controls::ROW_FOCUS)).over(surface),
            ),
        ] {
            let ground = ground.quantized();
            assert!(ratio(color(ink.muted), ground) < NAME_CONTRAST);
            for marked in [false, true] {
                let text = color(stop_ink(&ink, marked, wash)).quantized();
                assert_eq!(text.a, 1.);
                assert!(ratio(text, ground) >= NAME_CONTRAST);
            }
        }
    }
}
