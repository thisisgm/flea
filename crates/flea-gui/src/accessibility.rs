//! Synthetic controls share their painted viewport and a frame-local Click listener.
mod button;
pub(crate) use button::{button, checkbox};
pub(crate) mod listing;
pub(crate) mod query;
pub(crate) mod text;

use crate::state::Shell;
use gpui::{
    accesskit::{Action, Node, NodeId, Rect},
    px, relative, size, A11ySubtreeBuilder, App, Bounds, LayoutId, Pixels, Style, WeakEntity,
    Window,
};

pub(crate) struct PaneOwner {
    pub shell: WeakEntity<Shell>,
    pub side: usize,
}

impl PaneOwner {
    pub(crate) fn new(side: usize, cx: &gpui::Context<Shell>) -> Self {
        Self {
            shell: cx.entity().downgrade(),
            side,
        }
    }
}

pub(crate) fn fill_layout(window: &mut Window, cx: &mut App) -> LayoutId {
    let style = Style {
        size: size(relative(1.).into(), relative(1.).into()),
        ..Style::default()
    };
    window.request_layout(style, None, cx)
}

pub struct Viewport<T> {
    pub bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    scale: f32,
    clicks: Vec<(NodeId, T)>,
}

impl<T: 'static> Viewport<T> {
    pub(crate) fn new(bounds: Bounds<Pixels>, window: &Window) -> Self {
        Self {
            bounds,
            clip: bounds.intersect(&window.content_mask().bounds),
            scale: window.scale_factor(),
            clicks: Vec::new(),
        }
    }

    pub(crate) fn push(
        &mut self,
        builder: &mut A11ySubtreeBuilder,
        id: NodeId,
        bounds: Bounds<Pixels>,
        mut node: Node,
        click: Option<T>,
    ) -> Option<NodeId> {
        node.set_bounds(self.clipped_device_bounds(bounds)?);
        if !builder.push_child(id, node) {
            return None;
        }
        if let Some(target) = click {
            self.clicks.push((id, target));
        }
        Some(id)
    }

    fn clipped_device_bounds(&self, bounds: Bounds<Pixels>) -> Option<Rect> {
        let bounds = bounds.intersect(&self.clip);
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return None;
        }
        let [left, top, right, bottom] =
            [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                .map(|value| f64::from(f32::from(value) * self.scale));
        Some(Rect::new(left, top, right, bottom))
    }

    pub(crate) fn register(
        &mut self,
        window: &mut Window,
        handler: impl Fn(&T, &mut Window, &mut App) + Clone + 'static,
    ) {
        for (id, target) in self.clicks.drain(..) {
            let handler = handler.clone();
            window.on_a11y_action(id, Action::Click, move |_, window, cx| {
                handler(&target, window, cx);
            });
        }
    }
}

pub(crate) fn set_active_descendant(parent: &mut Node, id: Option<NodeId>, focused: bool) {
    if let Some(id) = id.filter(|_| focused) {
        parent.set_active_descendant(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{canvas, point, prelude::*, ContentMask, TestAppContext};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn accessibility_only_sets_an_active_descendant_for_a_focused_pushed_node() {
        let mut parent = Node::new(gpui::Role::Navigation);
        set_active_descendant(&mut parent, None, true);
        set_active_descendant(&mut parent, Some(NodeId(11)), false);
        assert_eq!(parent.active_descendant(), None);

        set_active_descendant(&mut parent, Some(NodeId(12)), true);
        set_active_descendant(&mut parent, None, true);
        set_active_descendant(&mut parent, Some(NodeId(13)), false);
        assert_eq!(parent.active_descendant(), Some(NodeId(12)));
    }

    struct ClippedRow(Rc<Cell<bool>>);

    impl Render for ClippedRow {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let checked_at_scale_two = self.0.clone();
            canvas(
                move |_, window, _| {
                    let bounds = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
                    let mask = ContentMask {
                        bounds: bounds(10., 20., 100., 100.),
                    };
                    window.with_content_mask(Some(mask), |window| {
                        let viewport: Viewport<()> =
                            Viewport::new(bounds(0., 0., 200., 200.), window);
                        let scale = f64::from(window.scale_factor());
                        assert_eq!(
                            viewport.clipped_device_bounds(bounds(12., 15., 50., 10.)),
                            Some(Rect::new(
                                12. * scale,
                                20. * scale,
                                62. * scale,
                                25. * scale
                            ))
                        );
                        assert_eq!(
                            viewport.clipped_device_bounds(bounds(12., 10., 50., 10.)),
                            None
                        );
                        checked_at_scale_two.set(scale == 2.);
                    });
                },
                |_, (), _, _| {},
            )
            .size_full()
        }
    }

    #[gpui::test]
    fn accessibility_clips_to_the_window_mask_before_scaling(cx: &mut TestAppContext) {
        let checked_at_scale_two = Rc::new(Cell::new(false));
        let (_, cx) = cx.add_window_view(|_, _| ClippedRow(checked_at_scale_two.clone()));
        cx.simulate_scale_factor_change(2.);
        cx.update(|window, cx| {
            assert_eq!(window.scale_factor(), 2.);
            window.refresh();
            window.draw(cx).clear(cx);
        });
        assert!(
            checked_at_scale_two.get(),
            "the clip checks must run at scale 2"
        );
    }
}
