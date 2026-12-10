//! The custom rail Element prepares text and publishes its current geometry.
use super::accessibility::{Control, Target};
use super::*;
use crate::accessibility::Viewport;

impl Element for RailElement {
    type RequestLayoutState = ();
    type PrepaintState = (Ready, Viewport<Target>, Vec<Control>);

    fn id(&self) -> Option<ElementId> {
        Some("places-rail".into())
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        Some(gpui::Role::Navigation)
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        node.set_label("Places");
    }

    fn a11y_synthetic_children(
        &mut self,
        (_, viewport, controls): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        self.accessible_rows(viewport, controls, builder);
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
        (crate::accessibility::fill_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Ready, Viewport<Target>, Vec<Control>) {
        let ready = self.prepaint_rows(bounds, window, cx);
        let controls = if window.is_a11y_active() {
            self.accessible_controls(cx)
        } else {
            Vec::new()
        };
        (ready, Viewport::new(bounds, window), controls)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (ready, viewport, _): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.accessible_actions(viewport, window);
        self.paint_rows(bounds, ready, window, cx);
    }
}
