//! Printer fields and the three-line Combine form from the approved boards.
use super::{
    controls::{self as c, Control},
    host::OutputView,
    model::Focus,
    preview::Preview,
    view::CHEVRON,
};
use crate::g2::file_ops::glyph::Glyph;
use flea::ui_logic_print_convert::{
    composition::{Layout, Spacing},
    output,
};
use gpui::{div, prelude::*, px, AnyElement, Context};
pub(super) fn print(
    view: &OutputView,
    s: &super::printing::Print,
    cx: &mut Context<OutputView>,
) -> Vec<AnyElement> {
    let p = &view.palette;
    if s.queried && s.destinations.is_empty() {
        return vec![div()
            .line_height(view.scale.px(20.))
            .child(view.catalog.tr("dialogs.output.no_printer"))
            .into_any_element()];
    }
    let ready = view.model.editable() && s.pending.is_none() && s.queried;
    let detail_ink = if ready {
        p.controls.control_ink
    } else {
        p.controls.disabled_ink
    };
    let bounds = view.printer_menu.bounds.clone();
    let centered =
        |label: gpui::Div| crate::controls::center_control_label(label, px(view.scale.body));
    let printer = c::wire(
        view,
        Control::Field(Focus::Printer),
        ready,
        crate::controls::text_field(
            div()
                .relative()
                .debug_selector(|| "op4-printer".into())
                .h(px(crate::controls::button_height(view.scale.body)))
                .px(view.scale.px(9.))
                .flex()
                .items_center()
                .gap(view.scale.px(8.))
                .when(!ready, |row| row.text_color(p.controls.disabled_ink))
                .child(centered(div().flex_1()).child(s.printer_name.clone()))
                .child(
                    centered(div())
                        .text_size(px(view.scale.caption))
                        .text_color(detail_ink)
                        .child(
                            if s.destinations
                                .iter()
                                .any(|d| d.name == s.printer && d.default)
                            {
                                view.catalog.tr("dialogs.output.default")
                            } else {
                                String::new()
                            },
                        ),
                )
                .child(Glyph::svg(CHEVRON, view.scale.of(12.), detail_ink))
                .child(
                    gpui::canvas(move |area, _, _| bounds.set(Some(area)), |_, _, _, _| {})
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .size_full(),
                ),
            p.controls,
            p.radius,
            ready && !view.printer_menu.opened() && view.paints_focus(Focus::Printer),
        ),
        cx,
    );
    let copies = c::named_enabled(
        view,
        view.catalog.tr("dialogs.output.copies"),
        c::field(
            view,
            Focus::Copies,
            s.copies.clone(),
            String::new(),
            ready,
            cx,
        ),
        ready,
    );
    let mut paired = div().flex().gap(view.scale.px(12.)).child(copies.flex_1());
    let paged = view
        .model
        .selection
        .as_ref()
        .is_some_and(|s| s.files.iter().any(|f| f.kind.paged()));
    if paged {
        paired = paired.child(
            c::named_enabled(
                view,
                view.catalog.tr("dialogs.output.pages"),
                c::field(
                    view,
                    Focus::Pages,
                    s.pages.clone(),
                    view.catalog.tr("dialogs.output.all"),
                    ready,
                    cx,
                ),
                ready,
            )
            .flex_1(),
        );
    }
    let checks = div()
        .flex()
        .gap(view.scale.px(12.))
        .child(
            c::check(
                view,
                Focus::Duplex,
                view.catalog.tr("dialogs.output.two_sided"),
                s.two_sided,
                ready && s.capabilities.duplex,
                cx,
            )
            .flex_1(),
        )
        .child(
            c::check(
                view,
                Focus::Grayscale,
                view.catalog.tr("dialogs.output.grayscale"),
                s.grayscale,
                ready && s.capabilities.color,
                cx,
            )
            .flex_1(),
        );
    vec![div()
        .flex()
        .flex_col()
        .gap(view.scale.px(16.))
        .child(c::named_enabled(
            view,
            view.catalog.tr("dialogs.output.printer"),
            printer,
            ready,
        ))
        .child(paired)
        .child(checks)
        .into_any_element()]
}

mod segments;
pub(super) use segments::CombineWidths;
use segments::{BACKGROUNDS, LAYOUTS, SPACINGS};

pub(super) fn combine(
    view: &OutputView,
    s: &super::combine::Combine,
    widths: CombineWidths,
    (room, max_body): (f32, f32),
    window: &gpui::Window,
    cx: &mut Context<OutputView>,
) -> Vec<AnyElement> {
    use crate::controls::{button_height, SegmentedTrack};
    let p = &view.palette;
    let scale = view.scale;
    let metrics = scale.segments();
    let offset = SegmentedTrack::well_offset(metrics);
    let gap = scale.of(16.);
    let split = widths.total(scale) <= room;
    let right_room = if split {
        room - widths.left - scale.of(24.)
    } else {
        room
    };
    let wrap_format = widths.columns + scale.of(24.) + widths.format > right_room;
    let rows = if split {
        2.
    } else if wrap_format {
        5.
    } else {
        4.
    };
    let caption = scale.body + scale.of(5.);
    let row = caption + SegmentedTrack::height(metrics) + 2. * offset;
    let error_height = if s.collision { caption } else { 0. };
    let name = caption + button_height(scale.body) + error_height;
    let needed = rows * (row + gap) + name + scale.of(flea::ui_logic_file_ops::card::GAP);
    // Below this preview height, keep the preview usable and let the form scroll.
    let preview_height = (max_body - needed - 1.).clamp(scale.of(112.).min(280.), 280.);
    let enabled = view.model.editable();
    let count = view.model.selection.as_ref().map_or(0, |s| s.files.len());
    let preview = view.body_scroll.observe(
        Control::Field(Focus::Preview),
        div()
            .debug_selector(|| "op4-preview".into())
            .relative()
            .h(px(preview_height))
            .flex_none()
            .border_1()
            .border_color(p.muted_frame)
            .rounded(px(p.radius))
            .bg(p.background)
            .overflow_hidden()
            .child(Preview::new(view))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                    view.pointer_image(event.position, false, cx)
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseUpEvent, _, cx| {
                    view.pointer_image(event.position, true, cx)
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    view.dragging = None;
                    cx.notify();
                }),
            ),
    );
    let layout = match s.settings.layout {
        Layout::Row => 0,
        Layout::Column => 1,
        Layout::Grid => 2,
    };
    let spacing = match s.settings.spacing {
        Spacing::None => 0,
        Spacing::Small => 1,
        Spacing::Large => 2,
    };
    let format = output::COMBINE_FORMATS
        .iter()
        .position(|f| *f == s.format)
        .unwrap_or(0);
    let backgrounds: &[&str] = if s.format == "jpg" {
        &BACKGROUNDS[1..]
    } else {
        BACKGROUNDS
    };
    let ground = backgrounds
        .iter()
        .position(|s_| *s_ == format!("{:?}", s.settings.background))
        .unwrap_or(0);
    let left_room = widths.left.min(room);
    let layouts = c::named_enabled(
        view,
        view.catalog.tr("dialogs.output.layout"),
        c::choices(
            view,
            Focus::Layout,
            LAYOUTS,
            widths.layout <= left_room,
            layout,
            enabled,
            cx,
        ),
        enabled,
    );
    let spacings = c::named_enabled(
        view,
        view.catalog.tr("dialogs.output.spacing"),
        c::choices(
            view,
            Focus::Spacing,
            SPACINGS,
            widths.spacing <= left_room,
            spacing,
            enabled,
            cx,
        ),
        enabled,
    );
    let columns = c::named_enabled(
        view,
        view.catalog.tr("dialogs.output.columns"),
        c::field(
            view,
            Focus::Columns,
            s.columns_text.clone(),
            String::new(),
            enabled && s.grid(),
            cx,
        )
        .h(px(SegmentedTrack::height(metrics)))
        .mt(px(offset))
        .mb(px(offset)),
        enabled && s.grid(),
    )
    .flex_none()
    .w(px(widths.columns.min(room)))
    .debug_selector(|| "op4-columns".into());
    let formats = c::named_enabled(
        view,
        view.catalog.tr("dialogs.output.format"),
        c::choices(
            view,
            Focus::Format,
            output::COMBINE_FORMATS,
            false,
            format,
            enabled,
            cx,
        ),
        enabled,
    )
    .items_start();
    let ground = c::named_enabled(
        view,
        view.catalog.tr("dialogs.output.background"),
        c::choices(
            view,
            Focus::Background,
            backgrounds,
            false,
            ground,
            enabled && s.background_enabled(count),
            cx,
        ),
        enabled && s.background_enabled(count),
    )
    .items_start()
    .debug_selector(|| "op4-background".into());
    let gap = px(gap);
    let first = div()
        .flex()
        .when(wrap_format, |line| line.flex_col().items_start().gap(gap))
        .when(!wrap_format, |line| line.gap(view.scale.px(24.)))
        .child(columns)
        .child(formats.min_w_0().w_full().flex_1());
    let form = div()
        .flex()
        .when(split, |form| form.gap(view.scale.px(24.)))
        .when(!split, |form| form.flex_col().gap(gap))
        .child(
            div()
                .flex_none()
                .w(px(left_room))
                .flex()
                .flex_col()
                .gap(gap)
                .child(layouts)
                .child(spacings),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(gap)
                .child(first)
                .child(ground),
        );
    let name = c::named_enabled(
        view,
        view.catalog.tr("dialogs.output.name"),
        c::field(
            view,
            Focus::Name,
            s.name.clone(),
            String::new(),
            enabled,
            cx,
        ),
        enabled,
    );
    let name = name.when(s.collision, |name| {
        name.child(super::collision::name_error(view, &s.name, room, window))
    });
    vec![
        preview.into_any_element(),
        div()
            .flex()
            .flex_col()
            .gap(view.scale.px(16.))
            .child(form)
            .child(name)
            .into_any_element(),
    ]
}
