use super::input::{selected_ink, SELECTION};
use crate::palette::{color, Theme};
use flea::theme::ratio;
use gpui::Hsla;

fn dark_theme() -> Theme {
    let mut theme = Theme::default();
    theme.surface.l = 0.20;
    theme.accent.l = 0.40;
    theme.muted.l = 0.48;
    theme.foreground.l = 0.78;
    theme.foreground_bright.l = 0.98;
    theme
}

fn selection_wash(theme: &Theme) -> flea::theme::Color {
    color(theme.surface).mix(color(theme.accent), SELECTION.into())
}

fn selected_contrast(ink: Hsla, theme: &Theme) -> f64 {
    ratio(color(ink), selection_wash(theme))
}

fn grey_wash(lightness: f32) -> Theme {
    let mut theme = dark_theme();
    theme.surface.s = 0.0;
    theme.accent.s = 0.0;
    theme.surface.l = lightness;
    theme.accent.l = lightness;
    theme
}

#[test]
fn selected_roles_clear_contrast_on_dark_and_light_washes() {
    let dark = dark_theme();
    let mut light = dark;
    light.surface.l = 0.95;
    light.accent.l = 0.20;
    light.muted.l = 0.49;
    light.foreground.l = 0.39;
    for ink in &mut light.code_inks {
        ink.l = 0.39;
    }
    for theme in [dark, light] {
        for ink in [theme.muted, theme.foreground]
            .into_iter()
            .chain(theme.code_inks)
        {
            let selected = selected_ink(ink, &theme);
            assert!(selected_contrast(selected, &theme) >= 6.2, "{selected:?}");
        }
    }
}

#[test]
fn already_legible_heading_stays_brighter_than_body_on_dark_wash() {
    let theme = dark_theme();
    let body = selected_ink(theme.foreground, &theme);
    let heading = selected_ink(theme.foreground_bright, &theme);
    assert_eq!(heading, theme.foreground_bright);
    assert!(color(heading).luminance() > color(body).luminance());
}

#[test]
fn selected_syntax_lifts_teal_only_as_far_as_needed() {
    let mut theme = dark_theme();
    let ink = &mut theme.code_inks[0];
    ink.h = 0.48;
    ink.s = 0.60;
    ink.l = 0.42;
    let ink = *ink;
    assert!(selected_contrast(ink, &theme) < 6.2);
    let selected = selected_ink(ink, &theme);
    assert_eq!((selected.h, selected.a), (ink.h, ink.a));
    assert_eq!(selected.s, ink.s + 0.25);
    assert!(selected.l > ink.l && selected.l < 0.75, "{selected:?}");
    assert!(selected_contrast(selected, &theme) >= 6.2);
}

#[test]
fn selected_ink_uses_the_cap_when_the_target_is_out_of_range() {
    let theme = grey_wash(0.44);
    let selected = selected_ink(theme.muted, &theme);
    assert_eq!(selected.l, 0.95);
    assert!(selected_contrast(selected, &theme) < 6.2);

    let theme = grey_wash(0.52);
    let selected = selected_ink(theme.muted, &theme);
    assert_eq!(selected.l, 0.08);
    assert!(selected_contrast(selected, &theme) < 6.2);
}

#[test]
fn dark_wash_preserves_bright_heading_when_target_is_unreachable() {
    let theme = grey_wash(0.42);
    let wash = selection_wash(&theme);
    assert!((0.14..0.16).contains(&wash.luminance()));
    let mut limit = theme.foreground_bright;
    limit.l = 1.0;
    assert!(ratio(color(limit), wash) < 6.2);

    let ink = theme.foreground_bright;
    let heading = selected_ink(ink, &theme);
    let body = selected_ink(theme.foreground, &theme);
    assert_eq!(heading, ink);
    assert!(heading.l > 0.95);
    assert!(selected_contrast(heading, &theme) >= selected_contrast(ink, &theme));
    assert!(color(heading).luminance() > color(body).luminance());
}

#[test]
fn light_wash_preserves_dark_heading_when_target_is_unreachable() {
    let mut theme = grey_wash(0.52);
    theme.foreground.l = 0.39;
    theme.foreground_bright.l = 0.04;
    let wash = selection_wash(&theme);
    let mut limit = theme.foreground_bright;
    limit.l = 0.0;
    assert!(ratio(color(limit), wash) < 6.2);

    let ink = theme.foreground_bright;
    let heading = selected_ink(ink, &theme);
    let body = selected_ink(theme.foreground, &theme);
    assert_eq!(heading, ink);
    assert!(heading.l < 0.08);
    assert!(selected_contrast(heading, &theme) >= selected_contrast(ink, &theme));
    assert!(color(heading).luminance() < color(body).luminance());
}

#[test]
fn grey_wash_above_crossover_darkens_ink_only_if_contrast_improves() {
    let mut theme = grey_wash(0.475);
    assert!((0.185..0.195).contains(&selection_wash(&theme).luminance()));

    let ink = theme.muted;
    let selected = selected_ink(ink, &theme);
    assert!(selected.l < ink.l);
    assert!(selected_contrast(selected, &theme) > selected_contrast(ink, &theme));

    theme.foreground_bright.s = 0.0;
    theme.foreground_bright.l = 1.0;
    let bright = theme.foreground_bright;
    assert_eq!(selected_ink(bright, &theme), bright);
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
