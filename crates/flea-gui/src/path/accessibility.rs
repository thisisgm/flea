//! Only fitted, drawn crumbs enter the navigation tree.
use super::*;
use crate::{accessibility::Viewport, path::view::Out};
use gpui::{
    accesskit::{Action, AriaCurrent, Node},
    A11ySubtreeBuilder, Context, Role, SharedString, WeakEntity,
};

pub struct Frame {
    viewport: Viewport<Target>,
    label: String,
    children: Vec<Child>,
}

struct Child {
    bounds: Bounds<Pixels>,
    node: Node,
    path: String,
    click: Option<Target>,
}

struct Target {
    slot: usize,
    revision: u64,
    from: SharedString,
    path: String,
}

impl Frame {
    pub(super) fn empty(bounds: Bounds<Pixels>, region: Bounds<Pixels>, window: &Window) -> Self {
        Self {
            viewport: Viewport::new_unmirrored(bounds, region, window),
            label: String::new(),
            children: Vec::new(),
        }
    }

    pub(super) fn children(&mut self, builder: &mut A11ySubtreeBuilder) {
        builder
            .parent_node()
            .set_label(std::mem::take(&mut self.label));
        for child in self.children.drain(..) {
            let id = builder.synthetic_node_id(&child.path);
            self.viewport
                .push(builder, id, child.bounds, child.node, child.click);
        }
    }

    pub(super) fn actions(&mut self, view: WeakEntity<PathView>, window: &mut Window) {
        self.viewport.register(window, move |target, _, cx| {
            let _ = view.update(cx, |view, cx| target.press(view, cx));
        });
    }
}

impl CrumbElement {
    pub(in crate::path) fn chrome_space(view: Entity<PathView>) -> Self {
        Self {
            a11y_visible: false,
            ..Self::new(view, Place::Chrome)
        }
    }

    pub(super) fn accessible_frame(
        &self,
        bounds: Bounds<Pixels>,
        pad: f32,
        trail: f32,
        window: &Window,
        cx: &App,
    ) -> Frame {
        if !(window.is_a11y_active() && self.a11y_visible) {
            return Frame::empty(bounds, bounds, window);
        }
        let view = self.view.read(cx);
        let strip_width = view.strips[self.place.slot()].width();
        let line = self.line_bounds(bounds, pad, strip_width, trail);
        let mut frame = Frame::empty(bounds, line, window);
        frame.label = view.catalog.tr("properties.path");
        frame.children = controls(view, self.place, bounds, pad);
        frame
    }
}

fn controls(view: &PathView, place: Place, bounds: Bounds<Pixels>, pad: f32) -> Vec<Child> {
    let slot = place.slot();
    let side = slot.saturating_sub(1);
    let strip = &view.strips[slot];
    let from = &view.inputs.paths[side];
    let height = bounds.size.height
        - if place == Place::Chrome {
            px(0.)
        } else {
            PANE_HAIRLINE
        };
    strip
        .crumbs()
        .iter()
        .enumerate()
        .filter_map(|(index, crumb)| {
            let (left, width) = strip.extent(index)?;
            if crumb.elided {
                return None;
            }
            let mut node = Node::new(Role::Button);
            if slot == 0 && view.inputs.address_path && view.inputs.cover.is_empty() {
                node.set_label(crate::row::shown_name(from).as_ref());
            } else {
                // A parent draws a separator after its label, except for the root slash itself.
                let label = crumb
                    .text
                    .strip_suffix('/')
                    .filter(|_| crumb.parent() && crumb.path != "/");
                node.set_label(label.unwrap_or(&crumb.text));
            }
            if crumb.last {
                node.set_aria_current(AriaCurrent::Location);
                node.set_selected(true);
            }
            if view.inputs.blocked {
                node.set_disabled();
            }
            let click = (crumb.parent() && !view.inputs.blocked).then(|| Target {
                slot,
                revision: strip.revision(),
                from: from.clone(),
                path: crumb.path.clone(),
            });
            if click.is_some() {
                node.add_action(Action::Click);
            }
            Some(Child {
                bounds: Bounds::new(
                    point(bounds.left() + px(pad + left), bounds.top()),
                    size(px(width), height),
                ),
                node,
                path: crumb.path.clone(),
                click,
            })
        })
        .collect()
}

impl Target {
    fn press(&self, view: &mut PathView, cx: &mut Context<PathView>) {
        let side = self.slot.saturating_sub(1);
        // Leaving Dual resets the shell's focus to side 0 before it syncs the chrome.
        if view.inputs.blocked
            || (self.slot == 0
                && (view.inputs.dual || view.entry.editing || view.inputs.side != side))
            || (self.slot > 0 && !view.inputs.dual)
            || view.inputs.paths[side] != self.from
            || view.strips[self.slot].revision() != self.revision
        {
            return;
        }
        if self.slot > 0 {
            view.inputs.side = side;
            cx.emit(Out::Focus(side));
        }
        cx.emit(Out::Open {
            side,
            path: self.path.clone(),
        });
    }
}

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;
