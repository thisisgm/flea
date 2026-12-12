//! The Display size scale keeps the effective stop distinct even in Follow mode.
use super::*;
use crate::palette::color;
use flea::theme::ensure_ratio;

const RULER: &str = "settings-size-ruler";

fn stop_ink(ink: &Ink, marked: bool, wash: Option<Hsla>) -> Hsla {
    let surface = color(ink.surface);
    let ground = wash.map_or(surface, |fill| color(fill).over(surface));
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
        let labels = |wash| [false, true].map(|marked| stop_ink(ink, marked, wash));
        let normal = labels(line.fill(ink));
        let hovered = line.hoverable(cx).then(|| labels(Some(ink.hover)));
        let index = line.index.or(line.hit);
        let hit = line.hit;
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
                        tick.on_click(cx.listener(move |view, _, _, cx| {
                            view.panel.press_shown(index, hit, Press::Pick(stop));
                            view.flush(cx);
                            cx.stop_propagation();
                        }))
                    })
            }))
    }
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
                Some(ink.hover),
                color(ink.foreground.opacity(0.08)).over(surface),
            ),
            (
                Line::row(row, index, true).fill(&ink),
                color(ink.accent.opacity(0.18)).over(surface),
            ),
        ] {
            let ground = ground.quantized();
            assert!(ratio(color(ink.muted), ground) < 4.5);
            for marked in [false, true] {
                let text = color(stop_ink(&ink, marked, wash)).quantized();
                assert_eq!(text.a, 1.);
                assert!(ratio(text, ground) >= 4.5);
            }
        }
    }
}
