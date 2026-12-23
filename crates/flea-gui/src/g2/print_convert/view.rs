//! The board card bodies; the shared operation grammar supplies every frame and ink.
use super::{
    controls::{self as c, Control},
    host::OutputView,
    model::{Card, Focus},
};
use crate::g2::file_ops::glyph::Glyph;
use flea::{ui_logic_file_ops::card as layout, ui_logic_print_convert::output::Kind};
use gpui::{div, prelude::*, px, relative, AnyElement, Context, Div, FontWeight};

fn rule(view: &OutputView, bleed: bool) -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .mx(view.scale.px(if bleed { -layout::PADDING } else { 0. }))
        .bg(view.palette.muted_frame.opacity(0.4))
}

const FORMAT_LIST_PADDING: f32 = 8.;

fn output(view: &OutputView, text: String) -> Div {
    view.observed
        .probe
        .attach(div(), "output")
        .flex()
        .flex_row()
        .mt(view.scale.px(3.))
        .text_size(px(view.scale.caption))
        .line_height(view.scale.px(OUTPUT_LINE_HEIGHT))
        .child(
            div()
                .flex_none()
                .text_color(view.palette.muted)
                .child(view.catalog.tr("dialogs.output.output")),
        )
        .child(
            div()
                .min_w_0()
                .text_color(view.palette.foreground)
                .child(text),
        )
}

pub fn card(
    view: &OutputView,
    room: (f32, f32),
    window: &gpui::Window,
    cx: &mut Context<OutputView>,
) -> Option<Div> {
    let p = &view.palette;
    let scale = view.scale;
    let padding = scale.of(layout::PADDING);
    let gap = scale.of(layout::GAP);
    let title_size = scale.of(layout::TITLE_SIZE);
    let model = &view.model;
    let card = model.card.as_ref()?;
    let horizontal_chrome = 2. * (padding + layout::BORDER);
    let fit = |preferred: f32| preferred.min((room.0 - 2. * padding).max(0.));
    // Keep the title, divider and buttons visible while the body scrolls.
    let bleed = matches!(card, Card::Convert(s) if s.kind != Kind::Office);
    let body_top_gap = if bleed {
        scale.of(FORMAT_LIST_PADDING)
    } else {
        gap
    };
    let chrome = 2. * layout::BORDER
        + 2. * padding
        + title_size * layout::LINE
        + layout::RULE
        + 2. * gap
        + body_top_gap
        + scale.of(layout::BUTTONS_MARGIN)
        + crate::controls::button_height(scale.body);
    let max_body = (room.1 - 2. * padding - chrome).max(0.);
    let (width, body) = match card {
        Card::Convert(s) => (fit(scale.of(394.)), convert(view, s, cx)),
        Card::Print(s) => {
            let preferred = if s.queried && s.destinations.is_empty() {
                448.
            } else {
                552.
            };
            (fit(scale.of(preferred)), super::forms::print(view, s, cx))
        }
        Card::Combine(s) => {
            let form =
                super::forms::CombineWidths::measure(view, view.editor.face.as_ref()?, window);
            let width = fit(scale.of(552.).max(form.total(scale) + horizontal_chrome));
            (
                width,
                super::forms::combine(
                    view,
                    s,
                    form,
                    (width - horizontal_chrome, max_body),
                    window,
                    cx,
                ),
            )
        }
    };
    let title = view
        .observed
        .title(div())
        .debug_selector(|| "op4-title".into())
        .flex()
        .items_center()
        .gap(view.scale.px(9.))
        .line_height(relative(layout::LINE))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(title_size))
                .font_weight(FontWeight::BOLD)
                .child(model.title(&view.catalog)),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(view.scale.caption))
                .text_color(p.muted)
                .child(view.catalog.tr("dialogs.output.esc")),
        );
    let label = match card {
        Card::Print(s) if s.queried && s.destinations.is_empty() => "setup",
        Card::Print(_) => "print",
        Card::Convert(_) => "convert",
        Card::Combine(_) => "combine",
    };
    let buttons = div()
        .debug_selector(|| "op4-buttons".into())
        .flex()
        .justify_end()
        .gap(view.scale.px(9.))
        .mt(scale.px(layout::BUTTONS_MARGIN))
        .child(c::button(
            view,
            Control::Cancel,
            view.catalog.tr("dialogs.output.cancel"),
            false,
            view.paints_focus(Focus::Cancel),
            model.can_cancel(),
            cx,
        ))
        .child(c::button(
            view,
            Control::Submit,
            view.catalog.tr(&format!("dialogs.output.{label}")),
            true,
            view.paints_focus(Focus::Submit),
            model.can_submit(),
            cx,
        ));
    let frame = view
        .observed
        .card(div())
        .debug_selector(|| "op4-card".into())
        .w(px(width))
        .p(px(padding))
        .flex()
        .flex_col()
        .gap(px(gap))
        .bg(p.surface)
        .border_1()
        .border_color(p.muted_frame)
        .rounded(px(p.radius))
        .text_size(px(view.scale.body))
        .text_color(p.foreground)
        .child(title)
        .child(rule(view, bleed).debug_selector(|| "op4-rule".into()))
        .child(
            view.body_scroll.body(
                view.observed
                    .probe
                    .attach(div(), "body")
                    .id("op4-body")
                    .debug_selector(|| "op4-body".into())
                    .flex()
                    .flex_col()
                    .mt(px(body_top_gap - gap))
                    .mx(px(-padding))
                    .px(px(padding))
                    .gap(px(gap))
                    .max_h(px(max_body))
                    .overflow_y_scroll()
                    .track_scroll(&view.body_scroll.handle)
                    .children(body),
            ),
        )
        .child(buttons)
        .when(matches!(card, Card::Convert(_)), |element| {
            view.observed.retain_convert(element)
        });
    let description = crate::accessibility::join_parts([model.error.as_str()]);
    Some(div().child(crate::accessibility::dialog(
        frame.id("op4-dialog"),
        model.title(&view.catalog),
        description,
    )))
}

fn convert(
    view: &OutputView,
    s: &super::convert::Convert,
    cx: &mut Context<OutputView>,
) -> Vec<AnyElement> {
    let p = &view.palette;
    let mut parts = vec![];
    if s.kind != Kind::Office {
        let colors = p.controls;
        let mut formats = div().flex().flex_col();
        let enabled = view.model.editable();
        let focused = enabled && view.paints_focus(Focus::Formats);
        for (i, format) in s.kind.formats().iter().enumerate() {
            let selected = *format == s.format;
            let (name, data) = if *format == "pdf" { FILE } else { IMAGE };
            let label = view.catalog.tr(&format!("dialogs.output.choice.{format}"));
            let (ink, glyph_ink) = if !enabled {
                (colors.disabled_ink, colors.disabled_ink)
            } else if selected {
                (colors.bright, colors.bright)
            } else {
                (colors.fg, p.muted_frame)
            };
            let row = div()
                .debug_selector(move || format!("review-op4-format-{i}"))
                .relative()
                .h(view.scale.px(37.))
                .flex_none()
                .flex()
                .items_center()
                .px(view.scale.px(10.))
                .gap(view.scale.px(9.))
                .child(Glyph::svg((name, data), view.scale.of(18.), glyph_ink))
                .child(
                    div()
                        .flex_1()
                        .text_color(ink)
                        .when(selected, |label| label.font_weight(FontWeight::BOLD))
                        .child(label.clone()),
                )
                .when(selected, |row| {
                    row.bg(crate::controls::row_wash(colors, true, false))
                        .child(Glyph::svg(c::CHECK, view.scale.of(14.), ink))
                })
                .when(focused && selected, |row| {
                    row.child(crate::controls::edge(colors.focus))
                })
                .on_mouse_move(
                    cx.listener(move |view, event: &gpui::MouseMoveEvent, _, _| {
                        view.pointer_position = Some(event.position);
                    }),
                );
            let control = Control::Choice(Focus::Formats, i);
            let row = c::wire(view, control, enabled, row, cx);
            let row = crate::controls::hover_row(
                row,
                colors,
                selected,
                enabled && crate::list::hover_wash::HoverWash::on(cx),
            );
            formats = formats.child(
                crate::accessibility::button(row, label, Some(selected), enabled)
                    .when(focused && s.cursor == i, |row| row.aria_active_descendant()),
            );
        }
        parts.push(
            div()
                .flex()
                .flex_col()
                .gap(view.scale.px(FORMAT_LIST_PADDING))
                .child(formats)
                .child(rule(view, true))
                .into_any_element(),
        );
    }
    match s.kind {
        Kind::Image => {
            let combine = s.format == "pdf"
                && view
                    .model
                    .selection
                    .as_ref()
                    .is_some_and(|s| s.files.len() > 1);
            parts.push(
                c::check(
                    view,
                    Focus::Check,
                    view.catalog.tr(if combine {
                        "dialogs.output.combine_pdf"
                    } else {
                        "dialogs.output.metadata"
                    }),
                    if combine { s.combine } else { s.strip },
                    view.model.editable() && (s.format != "pdf" || combine),
                    cx,
                )
                .mt(view.scale.px(2.))
                .into_any_element(),
            );
        }
        Kind::Pdf => parts.push(
            c::named_enabled(
                view,
                view.catalog.tr("dialogs.output.pages"),
                c::field(
                    view,
                    Focus::Pages,
                    s.pages.clone(),
                    view.catalog.tr("dialogs.output.all"),
                    view.model.editable(),
                    cx,
                ),
                view.model.editable(),
            )
            .into_any_element(),
        ),
        _ => (),
    }
    parts.push(output(view, convert_path(view, s)).into_any_element());
    parts
}

pub(super) fn convert_path(view: &OutputView, s: &super::convert::Convert) -> String {
    if s.kind == Kind::Pdf && s.outputs.len() > 1 {
        let first = s.outputs.first().unwrap();
        let last = s.outputs.last().unwrap().rsplit('/').next().unwrap_or("");
        view.catalog
            .tr_args("dialogs.output.output_range", &[first, last])
    } else {
        s.outputs.first().cloned().unwrap_or_default()
    }
}

const IMAGE: (&str, &[u8]) = ("op4-image", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M3 3h18v18H3z"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="m21 15-5-5L5 21"/></svg>"#);
const FILE: (&str, &[u8]) = ("op4-file", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M14 2H4v20h16V8zM14 2v6h6M8 13h8M8 17h8M8 9h2"/></svg>"#);
// The output line's own line height, which the Convert reader divides the painted box by.
pub(super) const OUTPUT_LINE_HEIGHT: f32 = 18.;
pub(super) const CHEVRON: (&str, &[u8]) = ("op4-chevron", br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="m6 9 6 6 6-6"/></svg>"#);
