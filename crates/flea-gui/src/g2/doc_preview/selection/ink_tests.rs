use super::input::selected_ink;
use crate::palette::Theme;

#[test]
fn dark_selection_lifts_muted_ink_and_keeps_heading_brighter() {
    let mut theme = Theme::default();
    theme.surface.l = 0.2;
    theme.muted.l = 0.55;
    theme.foreground.l = 0.78;
    theme.foreground_bright.l = 0.92;

    let muted = selected_ink(theme.muted, &theme);
    let body = selected_ink(theme.foreground, &theme);
    let heading = selected_ink(theme.foreground_bright, &theme);
    assert!(muted.l >= 0.86);
    assert!(heading.l > body.l);
    assert!(heading.l <= 0.95);
}

#[test]
fn selected_syntax_keeps_hue_and_saturation_on_dark_and_light_surfaces() {
    let mut theme = Theme::default();
    let inks = [theme.code_inks[0], theme.code_inks[1]];
    assert_ne!(inks[0].h, inks[1].h);
    for surface in [0.2, 0.5, 0.9] {
        theme.surface.l = surface;
        for ink in inks {
            let selected = selected_ink(ink, &theme);
            assert_eq!((selected.h, selected.s, selected.a), (ink.h, ink.s, ink.a));
            let range = if surface < 0.5 {
                0.86..=0.95
            } else {
                0.08..=0.22
            };
            assert!(range.contains(&selected.l));
        }
    }
}

thread_local! {
    static PAINTED_INKS: std::cell::RefCell<Option<Vec<gpui::Hsla>>> =
        const { std::cell::RefCell::new(None) };
}

pub(in crate::g2::doc_preview) fn record_painted_ink(ink: gpui::Hsla) {
    PAINTED_INKS.with_borrow_mut(|inks| {
        if let Some(inks) = inks {
            inks.push(ink);
        }
    });
}

pub(in crate::g2::doc_preview) fn painted_inks(draw: impl FnOnce()) -> Vec<gpui::Hsla> {
    PAINTED_INKS.with_borrow_mut(|inks| *inks = Some(Vec::new()));
    draw();
    PAINTED_INKS.with_borrow_mut(|inks| inks.take().unwrap())
}

struct SelectedSpan;

impl gpui::Render for SelectedSpan {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use super::{Position, Selection};
        use crate::g2::doc_preview::code::shape::glyphs;
        use gpui::{canvas, point, prelude::*, px};

        canvas(
            |_, _, _| (),
            |bounds, (), window, cx| {
                let run = glyphs(window, "Selected", &gpui::font("monospace"), px(14.));
                let origin = bounds.origin + point(px(0.), run.line().ascent);
                let mut selection = Selection::default();
                selection.chunk_text(0, "Selected".into());
                selection.span(0, 0, &run, bounds, bounds);
                selection.all(
                    Position {
                        chunk: 0,
                        byte: run.line().len,
                    },
                    window,
                    cx,
                );
                selection.draw_span(
                    &selection.spans[0],
                    &run,
                    origin,
                    Theme::default().muted,
                    window,
                    cx,
                );
            },
        )
        .size_full()
    }
}

#[gpui::test]
fn draw_span_paints_selected_ink(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;

    let theme = Theme::default();
    let handle = cx.add_window(|_, _| SelectedSpan);
    let painted = cx
        .update_window(handle.into(), |_, window, cx| {
            window.refresh();
            painted_inks(|| window.draw(cx).clear(cx))
        })
        .unwrap();
    let selected = selected_ink(theme.muted, &theme);
    assert_ne!(selected, theme.muted);
    assert_eq!(painted, [selected]);
}
