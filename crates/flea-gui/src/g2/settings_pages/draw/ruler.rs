//! The Display size scale keeps the effective stop distinct even in Follow mode.
use super::*;
use crate::palette::color;
use flea::theme::ensure_ratio;

fn stop_ink(ink: &Ink, marked: bool, lifted: bool) -> Hsla {
    let surface = color(ink.surface);
    let ground = if lifted {
        color(ink.hover).over(surface)
    } else {
        surface
    };
    let text = if marked { ink.foreground } else { ink.muted };
    let raised = ensure_ratio(color(text).quantized(), ground.quantized(), 4.5);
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
        let current = stop_ink(ink, true, line.lifted);
        let alternate = stop_ink(ink, false, line.lifted);
        let index = line.index.or(line.hit);
        let hit = line.hit;
        base.flex()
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
                            .h(self.px(18.))
                            .line_height(self.px(18.))
                            .text_color(if marked { current } else { alternate })
                            .when(marked, |label| label.font_weight(FontWeight::BOLD))
                            .child(SharedString::from(size.to_string())),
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
                        tick.cursor_pointer()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.panel.press_shown(index, hit, Press::Pick(stop));
                                view.flush(cx);
                                cx.stop_propagation();
                            }))
                    })
            }))
    }
}

#[test]
fn all_size_labels_clear_the_text_floor_on_resting_and_focused_rows() {
    use flea::theme::ratio;
    for (surface, foreground, muted) in [
        (0x13141c, 0xa9b1d6, 0x3e404e),
        (0xe8eaee, 0x303246, 0x888b96),
    ] {
        let ink = Ink::mixed(Ink {
            surface: gpui::rgb(surface).into(),
            foreground: gpui::rgb(foreground).into(),
            muted: gpui::rgb(muted).into(),
            ..Ink::default()
        });
        for lifted in [false, true] {
            let ground = if lifted {
                color(ink.hover).over(color(ink.surface))
            } else {
                color(ink.surface)
            }
            .quantized();
            assert!(ratio(color(ink.muted), ground) < 4.5);
            for marked in [false, true] {
                let text = color(stop_ink(&ink, marked, lifted)).quantized();
                assert_eq!(text.a, 1.);
                assert!(ratio(text, ground) >= 4.5);
            }
        }
    }
}
