//! Custom GPUI Element and overlay layer for the action wheel: zero per-hover path allocations.
use super::geometry::{self, WheelMetrics};
use super::glyphs;
use super::model::ActionWheel;
use crate::{palette::Theme, state::Shell};
use gpui::{
    div, fill, point, prelude::*, px, quad, App, Bounds, ContentMask, Corners, Div, Edges, Element,
    ElementId, Entity, FontWeight, GlobalElementId, Hsla, InspectorElementId, IntoElement,
    LayoutId, MouseButton, Pixels, Position, Style, TextAlign, TextRun, TransformationMatrix,
    Window,
};

const SCRIM_ALPHA: f32 = 0.10;
const DISC_ALPHA: f32 = 0.78;
const DISC_BORDER_ALPHA: f32 = 0.65;
const PETAL_ALPHA: f32 = 0.94;
const PETAL_BORDER_ALPHA: f32 = 0.70;
const HUB_ALPHA: f32 = 0.95;

pub fn layer(shell: &Entity<Shell>, window: &Window, cx: &mut App) -> Option<Div> {
    let now = cx.background_executor().now();
    let reduced = cx.reduce_motion();
    let viewport = window.viewport_size();
    let ui_scale = geometry::ui_scale_from_base(f32::from(shell.read(cx).active_typeface().base));
    let (visible, opened, animating) = shell.update(cx, |state, _| {
        let Some(wheel) = state.action_wheel.as_mut() else {
            return (false, false, false);
        };
        wheel.sync_layout(
            (f32::from(viewport.width), f32::from(viewport.height)),
            ui_scale,
        );
        let frame = wheel.sample_animation(now, reduced);
        let visible = wheel.visible();
        let opened = wheel.opened;
        if !visible && wheel.pending.is_none() {
            state.action_wheel = None;
        }
        (visible, opened, frame.animating)
    });
    if !visible {
        return None;
    }
    if animating {
        window.request_animation_frame();
    }
    let element = WheelElement {
        shell: shell.clone(),
    };
    if !opened {
        return Some(div().absolute().top_0().left_0().size_full().child(element));
    }
    let left = shell.clone();
    let right = shell.clone();
    let hover = shell.clone();
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                left.update(cx, |shell, cx| shell.action_wheel_click(event, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                right.update(cx, |shell, cx| {
                    shell.action_wheel_right_click(event, window, cx)
                });
            })
            .on_mouse_move(move |event, _, cx| {
                hover.update(cx, |shell, cx| {
                    if let Some(wheel) = shell.action_wheel.as_mut() {
                        wheel.pointer_at(f32::from(event.position.x), f32::from(event.position.y));
                        cx.notify();
                    }
                });
            })
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(element),
    )
}

struct WheelElement {
    shell: Entity<Shell>,
}

impl IntoElement for WheelElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for WheelElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            size: gpui::size(gpui::relative(1.).into(), gpui::relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let typeface = self.shell.read(cx).active_typeface();
        self.shell.update(cx, |state, cx| {
            let Some(wheel) = state.action_wheel.as_mut() else {
                return;
            };
            paint_wheel(wheel, bounds, theme, &typeface, window, cx);
        });
    }
}

fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: color.a * alpha,
        ..color
    }
}

struct LabelStyle<'a> {
    max_width: f32,
    size: Pixels,
    weight: FontWeight,
    color: Hsla,
    family: &'a gpui::SharedString,
}

fn paint_centered_text(
    text: &str,
    center: gpui::Point<Pixels>,
    style: LabelStyle<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let run = TextRun {
        len: text.len(),
        font: gpui::Font {
            family: style.family.clone(),
            weight: style.weight,
            ..Default::default()
        },
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(text.to_owned().into(), style.size, &[run], None);
    let draw_w = f32::from(shaped.width).min(style.max_width);
    let origin = point(
        window.pixel_snap(center.x - px(draw_w * 0.5)),
        window.pixel_snap(center.y - (shaped.ascent + shaped.descent) * 0.5),
    );
    let clip = Bounds::new(
        point(center.x - px(style.max_width * 0.5), center.y - style.size),
        gpui::size(px(style.max_width), style.size * 2.0),
    );
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        let _ = shaped.paint(origin, style.size * 1.4, TextAlign::Left, None, window, cx);
    });
}

fn paint_wheel(
    wheel: &mut ActionWheel,
    bounds: Bounds<Pixels>,
    theme: Theme,
    typeface: &crate::list::Typeface,
    window: &mut Window,
    cx: &mut App,
) {
    let opacity = wheel.frame.opacity;
    if opacity <= 0.0 {
        return;
    }
    let scale = wheel.current_scale();
    let total_scale = scale * wheel.ui_scale;
    let metrics = WheelMetrics::for_scale(wheel.ui_scale);
    let (cx_pos, cy_pos) = wheel.center;
    let dense = wheel.is_dense();
    let highlighted = wheel.highlighted;
    let center_text = wheel.center_text();
    let center_sub = wheel.center_sub_text();

    // Dim wash behind the dial.
    window.paint_quad(fill(
        bounds,
        with_alpha(theme.background, SCRIM_ALPHA * opacity),
    ));

    // Glass disc under the petals.
    let disc_r = metrics.backdrop * scale;
    let disc_bounds = Bounds::new(
        point(px(cx_pos - disc_r), px(cy_pos - disc_r)),
        gpui::size(px(disc_r * 2.0), px(disc_r * 2.0)),
    );
    window.paint_quad(quad(
        disc_bounds,
        Corners::all(px(disc_r)),
        with_alpha(theme.surface, DISC_ALPHA * opacity),
        Edges::all(px(1.0)),
        with_alpha(theme.muted_frame, DISC_BORDER_ALPHA * opacity),
        Default::default(),
    ));

    // Petals from cached paths.
    let items_snapshot: Vec<_> = wheel
        .items
        .iter()
        .map(|item| (item.label.clone(), item.glyph))
        .collect();
    let count = items_snapshot.len();
    let paths = wheel.sector_paths(1.0);
    for (idx, (fill_path, stroke_path)) in paths.iter().enumerate() {
        let lit = highlighted == Some(idx);
        let fill_color = if lit {
            with_alpha(theme.accent_frame, opacity)
        } else {
            with_alpha(theme.surface, PETAL_ALPHA * opacity)
        };
        let stroke_color = if lit {
            with_alpha(theme.accent, opacity)
        } else {
            with_alpha(theme.muted_frame, PETAL_BORDER_ALPHA * opacity)
        };
        window.paint_path(fill_path.clone(), fill_color);
        window.paint_path(stroke_path.clone(), stroke_color);
    }

    // Petal glyphs and labels.
    let glyph_size = if dense { 13.0 } else { 15.0 } * total_scale;
    let label_max_w = if dense { 78.0 } else { 92.0 } * total_scale;
    let label_px = if dense {
        px(f32::from(typeface.caption).max(9.0) * scale)
    } else {
        px(f32::from(typeface.body_small) * scale)
    };
    for (idx, (label, glyph_name)) in items_snapshot.iter().enumerate() {
        let (lx, ly) = geometry::label_point(idx, count);
        let center = point(px(cx_pos + lx * total_scale), px(cy_pos + ly * total_scale));
        let ink = with_alpha(
            if highlighted == Some(idx) {
                theme.background
            } else {
                theme.foreground
            },
            opacity,
        );
        let (key, svg) = glyphs::mark(glyph_name);
        let icon_bounds = Bounds::new(
            point(
                center.x - px(glyph_size * 0.5),
                center.y - px(glyph_size * 0.5 + 7.0 * total_scale),
            ),
            gpui::size(px(glyph_size), px(glyph_size)),
        );
        let _ = window.paint_svg(
            icon_bounds,
            key,
            Some(svg),
            TransformationMatrix::unit(),
            ink,
            cx,
        );
        paint_centered_text(
            label,
            point(center.x, center.y + px(8.5 * total_scale)),
            LabelStyle {
                max_width: label_max_w,
                size: label_px,
                weight: FontWeight::SEMIBOLD,
                color: ink,
                family: &typeface.font.family,
            },
            window,
            cx,
        );
    }

    // Center hub pill.
    let hub_w = metrics.hub_width * scale;
    let hub_h = metrics.hub_height * scale;
    let hub_bounds = Bounds::new(
        point(px(cx_pos - hub_w * 0.5), px(cy_pos - hub_h * 0.5)),
        gpui::size(px(hub_w), px(hub_h)),
    );
    let hub_border = if highlighted.is_some() {
        theme.accent
    } else {
        theme.muted_frame
    };
    window.paint_quad(quad(
        hub_bounds,
        Corners::all(px(hub_h * 0.5)),
        with_alpha(theme.surface, HUB_ALPHA * opacity),
        Edges::all(px(1.0)),
        with_alpha(hub_border, opacity),
        Default::default(),
    ));
    let title_ink = with_alpha(
        if highlighted.is_some() {
            theme.accent
        } else {
            theme.foreground
        },
        opacity,
    );
    paint_centered_text(
        &center_text,
        point(px(cx_pos), px(cy_pos - 6.0 * total_scale)),
        LabelStyle {
            max_width: 82.0 * total_scale,
            size: px(f32::from(typeface.body_small) * scale),
            weight: FontWeight::SEMIBOLD,
            color: title_ink,
            family: &typeface.font.family,
        },
        window,
        cx,
    );
    let sub_size = (f32::from(typeface.caption) - 2.0).max(8.0) * scale;
    paint_centered_text(
        &center_sub,
        point(px(cx_pos), px(cy_pos + 8.5 * total_scale)),
        LabelStyle {
            max_width: 84.0 * total_scale,
            size: px(sub_size),
            weight: FontWeight::NORMAL,
            color: with_alpha(theme.muted, opacity),
            family: &typeface.font.family,
        },
        window,
        cx,
    );
}

pub fn hit_hub(wheel: &ActionWheel, x: f32, y: f32) -> bool {
    let m = WheelMetrics::for_scale(wheel.ui_scale);
    let dx = x - wheel.center.0;
    let dy = y - wheel.center.1;
    dx.hypot(dy) < m.inner || (dx.abs() <= m.hub_width * 0.5 && dy.abs() <= m.hub_height * 0.5)
}

pub fn hit_outside_dial(wheel: &ActionWheel, x: f32, y: f32) -> bool {
    let m = WheelMetrics::for_scale(wheel.ui_scale);
    let dx = x - wheel.center.0;
    let dy = y - wheel.center.1;
    dx.hypot(dy) > m.backdrop
}
