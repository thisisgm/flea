//! The preview column's content inside the third-column host: the frame, the name and the facts under it.
use super::{
    bar::mark,
    glyph::Glyph,
    look::{self, Look},
    RasterState,
};
use crate::{g2::type_scale::TypeScale, list::Typeface};
use flea::ui_logic_preview_core::{facts::Fact, pixels::is_scalable_vector_name};
use gpui::{div, img, prelude::*, px, AnyElement, ImageSource, ObjectFit, SharedString, Window};
use std::path::PathBuf;

/// What the frame holds.
pub enum Frame {
    /// cols-preview-image, cols-preview-raw: the thumbnail fit to the 173 px frame.
    Picture { path: PathBuf, w: f64, h: f64 },
    /// multi-facts: one muted-frame mark per kind, front-most first.
    Stack(Vec<Glyph>),
    /// preview-column: a document runs to the column bottom; its content is the document unit's slot.
    Document(Option<AnyElement>),
}

pub enum Facts {
    /// The facts table: muted labels in one measured column, values in the foreground, 18 px rows 3 px apart.
    Table(Vec<Fact>),
    /// A tall kind's one line, the kind apart so it alone elides.
    Line { kind: String, tail: String },
}

pub struct Column {
    /// The host column's width, which the picture also fits.
    pub width: f32,
    /// The raster the host holds for this picture (#336), keyed by the device size it asked for.
    pub raster: RasterState,
    pub name: String,
    pub frame: Frame,
    pub facts: Facts,
}

fn caption(content: &str, ink: gpui::Hsla, scale: TypeScale) -> gpui::Div {
    div()
        .text_size(px(scale.caption))
        .line_height(scale.px(look::FACT_LINE))
        .text_color(ink)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(SharedString::from(content.to_owned()))
}

/// The label text box and inter-column gap, capped together at half the table so an elided label keeps clear of its value.
fn label_column(
    rows: &[Fact],
    table: f32,
    face: &Typeface,
    scale: TypeScale,
    window: &Window,
) -> (f32, f32) {
    let measure = |text: &str| {
        crate::g2::status_feedback::caption::measure(
            text.to_owned().into(),
            face.font.clone(),
            face.caption,
            px(0.),
            window,
        )
    };
    let board = scale.of(look::FACT_LABEL_W);
    let gutter = scale.of(look::FACT_LABEL_GAP);
    let widest = rows
        .iter()
        .map(|fact| measure(&fact.label))
        .fold(0., f32::max);
    let half = (table / 2.).floor().max(0.);
    let total = (widest + gutter).ceil().max(board).min(half);
    let gap = gutter.min(total);
    (total - gap, gap)
}

#[derive(gpui::IntoElement)]
struct ColumnElement {
    view: Column,
    look: Look,
}

impl RenderOnce for ColumnElement {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let look = self.look.on_ground(false, window, cx);
        let face = Typeface::for_window(window, cx);
        let scale = TypeScale::at(&face);
        let labels = match &self.view.facts {
            Facts::Table(rows) => {
                let table = self.view.width - 2. * scale.of(look::COLUMN_INSET);
                label_column(rows, table, &face, scale, window)
            }
            Facts::Line { .. } => (0., 0.),
        };
        let device = f64::from(window.scale_factor());
        render_column(self.view, &look, (scale, labels), device)
    }
}

/// Inset 14 px in the host's bounds: the frame, the 20 px name and the facts, 9 px apart.
pub fn column(view: Column, look: &Look) -> AnyElement {
    ColumnElement { view, look: *look }.into_any_element()
}

fn render_column(
    view: Column,
    look: &Look,
    (scale, (label_width, label_gap)): (TypeScale, (f32, f32)),
    device: f64,
) -> AnyElement {
    let frame_height = scale.of(look::COLUMN_FRAME);
    let framed = |d: gpui::Div| {
        d.relative()
            .overflow_hidden()
            .border_1()
            .border_color(look.muted_frame)
            .rounded(look.corner)
            .debug_selector(|| "pv1-column-frame".into())
    };
    let frame = match view.frame {
        Frame::Document(slot) => framed(div().flex_1().min_h_0()).children(slot),
        Frame::Picture { path, w, h } => {
            let room_w = f64::from(view.width - 2. * scale.of(look::COLUMN_INSET) - 2.);
            // The host's raster draws when it has one; a vector without one draws nothing, never img(path).
            let vector = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_scalable_vector_name);
            let fit = super::body::fit_painted(
                room_w,
                f64::from(frame_height - 2.),
                w,
                h,
                vector,
                device.recip(),
            );
            let (pw, ph) = fit.map_or((0., 0.), |f| (f.w as f32, f.h as f32));
            let source = view
                .raster
                .image
                .clone()
                .map(ImageSource::from)
                .or_else(|| (!vector).then(|| ImageSource::from(path.clone())));
            let mut picture = div()
                .w(px(pw))
                .h(px(ph))
                .flex_none()
                .debug_selector(|| "pv1-column-picture".into());
            if let Some(source) = source {
                picture = picture.child(img(source).size_full().object_fit(ObjectFit::Fill));
            }
            framed(
                div()
                    .h(px(frame_height))
                    .flex_none()
                    .flex()
                    .justify_center(),
            )
            .child(picture)
        }
        Frame::Stack(marks) => {
            let steps = marks.len().saturating_sub(1) as f32;
            let [mark_side, step_x, step_y] =
                [look::MARK, look::STACK_STEP_X, look::STACK_STEP_Y].map(|side| scale.of(side));
            let stack = div()
                .relative()
                .w(px(mark_side + steps * step_x))
                .h(px(mark_side + steps * step_y))
                .debug_selector(|| "pv1-column-stack".into())
                .children(marks.into_iter().enumerate().rev().map(|(i, glyph)| {
                    div()
                        .absolute()
                        .left(px((steps - i as f32) * step_x))
                        .top(px(i as f32 * step_y))
                        .child(mark(
                            glyph,
                            mark_side,
                            look.muted_frame.opacity(1. - i as f32 * look::STACK_FADE),
                        ))
                }));
            framed(
                div()
                    .h(px(frame_height))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center(),
            )
            .child(stack)
        }
    };
    let name = div()
        .h(scale.px(look::COLUMN_NAME))
        .flex_none()
        .text_size(px(scale.body))
        .line_height(scale.px(look::COLUMN_NAME))
        .text_color(look.foreground)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis_middle()
        .child(SharedString::from(view.name));
    let facts = match view.facts {
        Facts::Table(rows) => div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(look::FACT_ROW_GAP))
            .debug_selector(|| "pv1-column-facts".into())
            .children(rows.into_iter().map(|fact| {
                div()
                    .h(scale.px(look::FACT_ROW))
                    .pt(px(1.))
                    .flex()
                    .gap(px(label_gap))
                    .child(
                        caption(&fact.label, look.muted, scale)
                            .w(px(label_width))
                            .flex_none()
                            .debug_selector(|| "pv1-column-label".into()),
                    )
                    .child(
                        caption(&fact.value, look.foreground, scale)
                            .min_w_0()
                            .debug_selector(|| "pv1-column-value".into()),
                    )
            })),
        Facts::Line { kind, tail } => div()
            .h(scale.px(look::FACT_ROW))
            .flex_none()
            .flex()
            .debug_selector(|| "pv1-column-facts".into())
            .child(caption(&kind, look.foreground, scale).min_w_0())
            .child(caption(&tail, look.foreground, scale).flex_none()),
    };
    div()
        .absolute()
        .inset(scale.px(look::COLUMN_INSET))
        .flex()
        .flex_col()
        .gap(scale.px(look::GAP))
        .child(frame)
        .child(name)
        .child(facts)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{size, Context, Render, TestAppContext};

    struct ThinPicture {
        path: PathBuf,
        w: f64,
        h: f64,
    }

    impl Render for ThinPicture {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let look = Look::of_text(&window.text_style(), crate::palette::Theme::default());
            div().relative().size_full().child(column(
                Column {
                    width: 300.,
                    raster: RasterState::default(),
                    name: "thin picture".into(),
                    frame: Frame::Picture {
                        path: self.path.clone(),
                        w: self.w,
                        h: self.h,
                    },
                    facts: Facts::Table(Vec::new()),
                },
                &look,
            ))
        }
    }

    #[gpui::test]
    fn thin_column_pictures_overlap_the_frame_by_a_device_pixel(cx: &mut TestAppContext) {
        let root = super::super::photo_tests::Root::new();
        for (w, h) in [(4096, 1), (1, 4096)] {
            let path = root.0.join(format!("{w}x{h}.png"));
            image::RgbImage::new(w, h).save(&path).unwrap();
            let (_, cx) = cx.add_window_view(|_, _| ThinPicture {
                path,
                w: f64::from(w),
                h: f64::from(h),
            });
            cx.simulate_resize(size(px(300.), px(400.)));
            for scale in [1., 2.] {
                cx.simulate_scale_factor_change(scale);
                cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
                let picture = cx.debug_bounds("pv1-column-picture").unwrap();
                let frame = cx.debug_bounds("pv1-column-frame").unwrap();
                let overlap = picture.intersect(&frame).size;
                let minimum = px(scale.recip());
                assert_eq!(picture.size.width.min(picture.size.height), minimum);
                assert!(overlap.width >= minimum && overlap.height >= minimum);
            }
            cx.update(|window, _| window.remove_window());
        }
    }

    struct Labels(&'static str);

    impl Render for Labels {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let look = Look::of_text(&window.text_style(), crate::palette::Theme::default());
            div().relative().size_full().child(column(
                Column {
                    width: 300.,
                    raster: RasterState::default(),
                    name: "photo.jpg".into(),
                    frame: Frame::Stack(Vec::new()),
                    facts: Facts::Table(vec![Fact {
                        label: self.0.into(),
                        value: "a long value that cannot fit beside its label ".repeat(3),
                    }]),
                },
                &look,
            ))
        }
    }

    #[gpui::test]
    fn wide_fact_labels_never_run_into_their_values(cx: &mut TestAppContext) {
        for label in [
            "Size",
            "Points at",
            "\u{c4}nderungsdatum",
            "A label far wider than half of the whole table",
        ] {
            let (_, cx) = cx.add_window_view(|_, _| Labels(label));
            cx.simulate_resize(size(px(300.), px(400.)));
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let name = cx.debug_bounds("pv1-column-label").unwrap();
            let value = cx.debug_bounds("pv1-column-value").unwrap();
            let scale = cx.update(|window, cx| TypeScale::at(&Typeface::for_window(window, cx)));
            let gutter = scale.of(look::FACT_LABEL_GAP);
            assert!(
                value.left() - name.right() >= px(gutter),
                "{label}: clearance {:?} < {gutter}",
                value.left() - name.right()
            );
            let inset = scale.of(look::COLUMN_INSET);
            assert!(value.right() <= px(300. - inset), "{label}");
            let (board, half) = (scale.of(look::FACT_LABEL_W), (150. - inset).floor());
            let total = f32::from(value.left() - name.left());
            match label {
                "Size" => assert_eq!(total, board, "a short label keeps the board's column"),
                "Points at" => assert!(total >= board && total <= half, "{total}"),
                "\u{c4}nderungsdatum" => {
                    assert!(
                        total > board && total <= half,
                        "{label}: {total} must widen past {board} within {half}"
                    )
                }
                _ => assert_eq!(total, half, "a long label ends at half the table"),
            }
            cx.update(|window, _| window.remove_window());
        }
    }
}
