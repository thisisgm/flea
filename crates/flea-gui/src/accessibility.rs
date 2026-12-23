//! Synthetic controls share their painted viewport and a frame-local Click listener.
mod button;
pub(crate) use button::{button, button_described, checkbox};
pub(crate) mod listing;
mod live;
pub(crate) use live::{announcement, dialog, join_parts};
#[cfg(test)]
mod live_surface_tests;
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

#[derive(Clone, Copy)]
enum Mirror {
    Window(Pixels),
    Shift { width: Pixels, delta: Pixels },
}

pub struct Viewport<T> {
    pub bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    scale: f32,
    mirror: Option<Mirror>,
    clicks: Vec<(NodeId, T)>,
}

impl<T: 'static> Viewport<T> {
    pub(crate) fn new(bounds: Bounds<Pixels>, window: &Window) -> Self {
        Self {
            bounds,
            clip: bounds.intersect(&window.content_mask().bounds),
            scale: window.scale_factor(),
            mirror: window
                .layout_mirrored()
                .then(|| Mirror::Window(window.viewport_size().width)),
            clicks: Vec::new(),
        }
    }

    /// A synthetic subtree painted inside `with_unmirrored(region, ...)` shifts by `region` while clipping to `bounds`.
    pub(crate) fn new_unmirrored(
        bounds: Bounds<Pixels>,
        region: Bounds<Pixels>,
        window: &Window,
    ) -> Self {
        Self {
            bounds,
            clip: bounds.intersect(&window.content_mask().bounds),
            scale: window.scale_factor(),
            mirror: window.layout_mirrored().then(|| {
                let width = window.viewport_size().width;
                let delta = window.pixel_snap(width - region.right() - region.left());
                Mirror::Shift { width, delta }
            }),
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

    pub(crate) fn clipped_device_bounds(&self, bounds: Bounds<Pixels>) -> Option<Rect> {
        let bounds = match self.mirror {
            None => bounds.intersect(&self.clip),
            Some(Mirror::Window(width)) => {
                let bounds = bounds.intersect(&self.clip);
                Bounds::new(
                    gpui::point(width - bounds.right(), bounds.top()),
                    bounds.size,
                )
            }
            Some(Mirror::Shift { width, delta }) => {
                let shifted = Bounds::new(
                    gpui::point(bounds.left() + delta, bounds.top()),
                    bounds.size,
                );
                let clip = Bounds::new(
                    gpui::point(width - self.clip.right(), self.clip.top()),
                    self.clip.size,
                );
                shifted.intersect(&clip)
            }
        };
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

    #[test]
    fn mirrored_viewport_reflects_normal_bounds_and_shifts_unmirrored_bounds() {
        let rect = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let mirrored: Viewport<()> = Viewport {
            bounds: rect(0., 0., 1000., 500.),
            clip: rect(0., 0., 1000., 500.),
            scale: 1.,
            mirror: Some(Mirror::Window(px(1000.))),
            clicks: Vec::new(),
        };
        assert_eq!(
            mirrored.clipped_device_bounds(rect(0., 20., 100., 30.)),
            Some(Rect::new(900., 20., 1000., 50.))
        );
        let unmirrored: Viewport<()> = Viewport {
            bounds: rect(100., 0., 400., 40.),
            clip: rect(100., 0., 400., 40.),
            scale: 1.,
            mirror: Some(Mirror::Shift {
                width: px(1000.),
                delta: px(1000. - 500. - 100.),
            }),
            clicks: Vec::new(),
        };
        assert_eq!(
            unmirrored.clipped_device_bounds(rect(100., 0., 30., 40.)),
            Some(Rect::new(500., 0., 530., 40.))
        );
        // A short unmirrored region inside a wide bar shifts by the region, not the bar.
        let short_in_wide: Viewport<()> = Viewport {
            bounds: rect(100., 0., 800., 32.),
            clip: rect(100., 0., 800., 32.),
            scale: 1.,
            mirror: Some(Mirror::Shift {
                width: px(1000.),
                delta: px(1000. - 220. - 100.),
            }),
            clicks: Vec::new(),
        };
        assert_eq!(
            short_in_wide.clipped_device_bounds(rect(100., 0., 40., 32.)),
            Some(Rect::new(780., 0., 820., 32.))
        );
    }
}
