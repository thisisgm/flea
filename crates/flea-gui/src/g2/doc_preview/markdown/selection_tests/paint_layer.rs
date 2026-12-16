use super::*;
use crate::g2::doc_preview::markdown::paint::Op;
use gpui::{canvas, Bounds};

struct PaintOps(Entity<MarkdownView>);

impl Render for PaintOps {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let view = self.0.clone();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                view.read(cx).paint(bounds, window, cx);
            },
        )
        .size_full()
    }
}

#[test]
fn markdown_paint_layer_keeps_nested_masks_and_selection_order() {
    let (mut cx, handle, view) = mount(
        false,
        false,
        "Selected text",
        vec![Block::run("Selected text")],
    );
    let (start, end) = view.read_with(&cx, |view, _| {
        let span = &view.selection.spans[0];
        (
            point(span.bounds.left(), span.bounds.center().y),
            point(span.bounds.right(), span.bounds.center().y),
        )
    });
    let mut visual = VisualTestContext::from_window(handle.into(), &cx);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());

    let outer = (10., 5., 70., 90.);
    let inner = (45., 2., 100., 60.);
    let colors = palette();
    let quad = |color| Op::Quad {
        rect: (0., 0., 200., 100.),
        color,
    };
    view.update(&mut cx, |view, _| {
        assert!(view.selection.range().is_some());
        let text = view.ops.pop().expect("paragraph glyph run");
        assert!(matches!(
            text,
            Op::Text {
                selected: Some(_),
                ..
            }
        ));
        view.ops = vec![
            Op::Clip {
                rect: outer,
                len: 6,
            },
            quad(colors.code),
            Op::Clip {
                rect: inner,
                len: 3,
            },
            quad(colors.accent_frame),
            text,
            Op::Decoration {
                rect: (0., f32::from(start.y), 200., 1.),
                color: colors.foreground,
            },
            quad(colors.code),
            Op::Quad {
                rect: (0., 95., 200., 5.),
                color: colors.foreground,
            },
        ];
    });
    let paint = cx.open_window(size(px(200.), px(100.)), |_, _| PaintOps(view));
    cx.update_window(paint.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        let bounds =
            |(x, y, w, h)| Bounds::new(point(px(x), px(y)), size(px(w), px(h))).scale(scale);
        let quads = window.painted_quads();
        let [outer_quad, inner_quad, restored_quad, outside_quad, wash, decoration] =
            quads.as_slice()
        else {
            panic!(
                "expected four document quads, the selection wash, and a decoration, got {}",
                quads.len()
            );
        };
        assert_eq!(outer_quad.content_mask.bounds, bounds(outer));
        assert_eq!(inner_quad.content_mask.bounds, bounds((45., 5., 35., 57.)));
        assert_eq!(restored_quad.content_mask.bounds, bounds(outer));
        assert_eq!(
            outside_quad.content_mask.bounds,
            bounds((0., 0., 200., 100.))
        );
        assert_eq!(outer_quad.order, inner_quad.order);
        assert_eq!(inner_quad.order, restored_quad.order);
        assert_eq!(restored_quad.order, outside_quad.order);
        assert!(wash.order > inner_quad.order);
        assert!(decoration.order > wash.order);
        assert_eq!(
            decoration.content_mask.bounds,
            inner_quad.content_mask.bounds
        );
        let mask = wash.content_mask.bounds;
        let clip = inner_quad.content_mask.bounds;
        assert_eq!(mask, mask.intersect(&clip));
        assert_eq!((mask.left(), mask.right()), (clip.left(), clip.right()));
    })
    .unwrap();
}

#[test]
fn selected_markdown_paints_the_run_ink() {
    use crate::g2::doc_preview::selection::{ink_tests::painted_inks, input::selected_ink};

    let theme = crate::palette::Theme::default();
    let hex = super::super::super::style::hex(theme.accent);
    let markup = format!("<font color=\"{hex}\">Selected</font>");
    let (mut cx, handle, view) = mount(false, false, &markup, vec![Block::run(&markup)]);
    let (at, ink) = view.read_with(&cx, |view, _| {
        let [span] = view.selection.spans.as_slice() else {
            panic!("expected one colored span");
        };
        let ink = view
            .ops
            .iter()
            .find_map(|op| match op {
                Op::Text { color, .. } => Some(*color),
                _ => None,
            })
            .expect("colored glyph run");
        (span.bounds.center(), ink)
    });
    let selected = selected_ink(ink, &theme);
    assert_ne!(selected, palette().foreground);
    assert_ne!(selected, ink);

    let mut visual = VisualTestContext::from_window(handle.into(), &cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    visual.simulate_keystrokes("ctrl-a");
    let painted = cx
        .update_window(handle.into(), |_, window, cx| {
            window.refresh();
            painted_inks(|| window.draw(cx).clear(cx))
        })
        .unwrap();
    assert_eq!(painted, [selected]);
}
