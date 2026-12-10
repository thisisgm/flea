//! Synthetic controls share their painted viewport and a frame-local Click listener.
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
        let bounds = bounds.intersect(&self.clip);
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return None;
        }
        let [left, top, right, bottom] =
            [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                .map(|value| f64::from(f32::from(value) * self.scale));
        node.set_bounds(Rect::new(left, top, right, bottom));
        if !builder.push_child(id, node) {
            return None;
        }
        if let Some(target) = click {
            self.clicks.push((id, target));
        }
        Some(id)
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
